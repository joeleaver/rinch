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
use style::shared_lock::Locked;
use style::stylist::Stylist;
// CSSPixel and DevicePixel are used via euclid::Size2D type parameters

use crate::node::RawNodeId;
use crate::node::{DirtyFlags, NodeTree};

mod attach;
mod content;
mod create;
mod focus;
mod inline_style;
mod layout;
mod scroll;
mod tree;
mod window_rects;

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
}

impl Default for DeviceParams {
    fn default() -> Self {
        Self {
            root_font_size: 16.0,
            device_pixel_ratio: 1.0,
            root_style: None,
            font_metrics: Default::default(),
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
        PrefersColorScheme::Light,
        Default::default(),
        Default::default(),
    );
    // A fresh Device starts at the 16px initial — restore the root element's
    // font-size so a rebuild doesn't erase the `rem` basis.
    device.set_root_font_size(params.root_font_size);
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
    /// [`Self::set_animation_clock_ms`].
    animation_clock_ms: Option<f64>,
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
    /// App author stylesheets (`load_css`), in insertion (source) order. They
    /// are the web's `<head>` sheets: after the theme slot, before every
    /// `<style>` element's sheet.
    pub(crate) author_stylesheets: Vec<style::stylesheets::DocumentStyleSheet>,
    /// The reduced-motion preference this document's sheets were parsed with
    /// (#2209, `crate::reduced_motion`). Starts as the process's.
    pub(crate) reduced_motion: bool,
    /// Every author sheet whose source names `prefers-reduced-motion`, with
    /// that source, so a change of preference can re-parse it. Entries for
    /// sheets that left the document are dropped when it changes.
    pub(crate) motion_sheets: Vec<(style::stylesheets::DocumentStyleSheet, String)>,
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
    /// (`sheets.rs`, `sheet_addr`): only these are walked for the layer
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
    set_pref!("layout.css.properties-and-values.enabled", false);
    set_pref!("layout.css.alpha-color-function.enabled", false);
    set_pref!("layout.css.calc-typed-arithmetic.enabled", false);
    set_pref!("layout.css.color-mix-multi-color.enabled", false);
    set_pref!("layout.css.revert-rule.enabled", false);
    set_pref!("layout.css.supports.at-rule.enabled", false);
}

impl RinchDocument {
    /// Process-unique document identity (see
    /// [`DomTree::doc_key`](rinch_core::dom::DomTree::doc_key)) —
    /// inherent accessor so callers holding a concrete `RinchDocument` don't
    /// need the trait in scope.
    pub fn doc_key(&self) -> u64 {
        self.doc_key
    }

    /// Create a new document with root and body nodes.
    pub fn new() -> Self {
        set_stylo_prefs();

        // Create the Stylo Device with default viewport and settings
        let device_params = DeviceParams::default();
        let device = build_device(800.0, 600.0, &device_params);

        let stylist = Stylist::new(device, QuirksMode::NoQuirks);

        let mut doc = Self {
            doc_key: rinch_core::dom::next_doc_key(),
            animation_clock_ms: None,
            tree: NodeTree::new(),
            font_cx: crate::fonts::new_font_context(),
            layout_cx: parley::LayoutContext::new(),
            stylist,
            device_params,
            theme_stylesheet: None,
            author_stylesheets: Vec::new(),
            reduced_motion: crate::reduced_motion::prefers_reduced_motion(),
            motion_sheets: Vec::new(),
            style_elements: Vec::new(),
            style_element_sheets: Vec::new(),
            style_elements_stale: false,
            sheet_invalidations_pending: false,
            author_layer_order: Vec::new(),
            layered_sheets: std::collections::HashSet::new(),
            has_bare_focus_rules: false,
            viewport_units_used: false,
            has_before_rules: true,
            has_after_rules: true,
            snapshots: style::selector_parser::SnapshotMap::new(),
            snapshot_ids: Vec::new(),
            style_bloom: Box::default(),
            style_bloom_filled: Vec::new(),
            style_sharing: Default::default(),
        };

        // `reload_image` reaches every live document that holds the source,
        // by its key: the cache records its sources under it (#1493).
        crate::image_cache::register_document(doc.doc_key);
        doc.tree.image_cache.set_doc_key(doc.doc_key);

        // Set up default file-based image loader
        // One instance for the process, so documents share their decodes (#2757).
        doc.tree.image_loader = Some(crate::image_cache::default_file_loader());

        // Load User-Agent stylesheet with default display values for HTML elements
        doc.load_ua_stylesheet();

        doc
    }

    /// Load the User-Agent stylesheet with default display values for HTML elements.
    /// Without this, all elements default to display: inline in Stylo.
    fn load_ua_stylesheet(&mut self) {
        use style::media_queries::MediaList;
        use style::stylesheets::{
            AllowImportRules, DocumentStyleSheet, Origin, Stylesheet, UrlExtraData,
        };

        // Basic UA stylesheet defining block-level elements
        // Note: Stylo's initial border-width is 'medium' (3px), so we reset it to 0
        let ua_css = r#"
            * {
                border-width: 0;
            }

            html, body, div, section, article, aside, header, footer, main, nav,
            h1, h2, h3, h4, h5, h6, p, blockquote, pre, figure, figcaption,
            ul, ol, menu, dir, dl, dt, dd, form, fieldset, legend, hr,
            address, details, summary {
                display: block;
            }

            /* #725: `li` is `display: list-item`, not plain `block` — the
               only thing that makes `resolve_list_marker` draw a marker for
               it at all (it reads Stylo's `Display::is_list_item`). Its box
               lays out as a `block` one does: `DisplayValue::ListItem` maps
               to `taffy::Display::Block` and `DisplayMode::Block`. */
            li {
                display: list-item;
            }

            head, style, script, link, meta, title, noscript {
                display: none;
            }

            span, a, em, strong, b, i, u, s, sub, sup, small, mark, abbr, cite,
            code, kbd, samp, var, q, dfn, time, label, br, wbr {
                display: inline;
            }

            /* The `dir` attribute (HTML's rendering section, #2588): an
               explicit `ltr`/`rtl` sets `direction`, and every `dir`
               isolates its element, as do `<bdi>` and `<output>`; `<bdo>`
               overrides. `dir=auto` (and a `<bdi>` with no `dir`) takes its
               `direction` from its text's first strong letter, which is not
               a rule: the cascade maps it as a presentational hint
               (`legacy_hints::auto_direction`, #2272). A `<textarea>` or
               `<pre>` with `dir=auto` is `plaintext`, as in Chrome, so each
               of its paragraphs takes its own. (HTML also isolates `div`, `p`
               and the other block elements; that only shows when one is made
               `display: inline`, and is left out.) */
            [dir=ltr i] {
                direction: ltr;
            }
            [dir=rtl i] {
                direction: rtl;
            }
            bdi, output, [dir] {
                unicode-bidi: isolate;
            }
            textarea[dir=auto i], pre[dir=auto i] {
                unicode-bidi: plaintext;
            }
            bdo, bdo[dir] {
                unicode-bidi: isolate-override;
            }

            /* `bolder`, not `bold`: the HTML Standard's rule and Chrome's.
               A `<strong>` is one step heavier than its parent, by CSS Fonts'
               relative-weight table (under 350: 400; under 550: 700; under
               900: 900), so inside a bold heading it is 900, and under a 300
               parent it is 400. `bold` gave 700 everywhere, the same answer
               only under a parent of 350 to 549. Where a family has a face
               heavier than its bold (a host whose Arial includes Arial Black),
               a `<strong>` in a bold heading takes that face, as in Chrome. */
            strong, b {
                font-weight: bolder;
            }

            em, i {
                font-style: italic;
            }

            /* The heading scale, verbatim from the HTML Standard's rendering
               section and measured against Chrome 150 (issue #627). rinch used
               to name h1–h6 only in the `display: block` rule above, so a bare
               `<h1>` computed 16px/400/no-margin — body text — while `rinch-web`
               ran on the browser's own UA sheet and rendered a heading. That
               divergence is the defect; these are the browser's numbers.

               `em`, not px, at both sites and deliberately: the scale is
               relative to the *inherited* size (an `<h1>` in a 32px container is
               64px), and an `em` in `margin` resolves against the element's
               **own** computed font-size, so an author `font-size` moves the
               margins with it — `<h1 style="font-size: 12px">` gets 8.04px of
               margin in Chrome, not 21.44px. Both facts are invisible at the
               default root size, where 2em is exactly 32px and 0.67em of either
               font-size is exactly 21.44px; `ua_heading_typography_tests` samples
               off that fixed point.

               Cascade rules, never a post-cascade patch — #616/#618 deleted the
               tag fixup that used to stamp `font-weight` after the cascade,
               precisely because an author `font-weight: normal` could not beat
               it. An author declaration beats these, which is the #616
               handshake `an_author_declaration_beats_the_new_ua_heading_rules`
               pins. */
            h1 { font-size: 2em;    margin-block: 0.67em; }
            h2 { font-size: 1.5em;  margin-block: 0.83em; }
            h3 { font-size: 1.17em; margin-block: 1em; }
            h4 { font-size: 1em;    margin-block: 1.33em; }
            h5 { font-size: 0.83em; margin-block: 1.67em; }
            h6 { font-size: 0.67em; margin-block: 2.33em; }

            h1, h2, h3, h4, h5, h6 {
                font-weight: bold;
            }

            /* A `<th>` is bold, and centred under a parent of no alignment.

               `font-weight` is plainly real. `text-align` is real as a computed
               value everywhere, and takes visible effect wherever the cell is
               given a block display — which the rich-text editor does
               (`rinch-editor-view/src/styles.rs`: `td, th { display: block }`).
               On a *default* `<th>` it is inert, because rinch reads alignment
               from the IFC root and a `display: inline` cell establishes no
               inline formatting context.

               **`-moz-center-or-inherit`, not `center`, and the difference is
               observable.** The HTML Standard makes this rule conditional — it
               matches "th elements that have a parent node whose computed value
               for the 'text-align' property is its initial value" — so a `<th>`
               under an alignment its parent actually declares must *inherit*
               that, not be re-centred. Chrome implements the condition as its
               own private `-internal-center`; measured in Chrome 150, a `<th>`
               under a `text-align: right` ancestor computes `right`, under
               `justify` computes `justify`, and — the case that pins the wording
               — a `<th>` in a `<table style="text-align: start">` inside a
               `text-align: right` div computes `center` again, because the
               condition is on the **parent node**, not on any ancestor.

               Stylo 0.11 carries exactly this value (`MozCenterOrInherit`, whose
               own doc comment quotes the same spec paragraph). It is not
               gecko-gated, and it parses whenever `chrome_rules_enabled()` — i.e.
               for any non-author origin, which this sheet is
               (`Origin::UserAgent`, below). **An author stylesheet cannot use it**
               and will have the declaration dropped; that asymmetry is the whole
               reason the value exists.

               Spelling it `center` instead is a silent, *unconditional* centring
               that matches Chrome only where the parent declares no alignment —
               which is every fixture that does not go looking, and was the
               surviving mutant this rule shipped with. `a_th_inherits_an_alignment_its_parent_declares`
               samples off that fixed point. */
            th {
                font-weight: bold;
                text-align: -moz-center-or-inherit;
            }

            center { display: block; text-align: -moz-center-or-inherit; }

            /* The HTML Standard's tables section (rendering 15.3.8). */
            table {
                display: table;
                box-sizing: border-box;
                border-spacing: 2px;
                border-collapse: separate;
                text-indent: initial;
            }
            caption { display: table-caption; text-align: center; }
            colgroup { display: table-column-group; }
            col { display: table-column; }
            thead { display: table-header-group; vertical-align: middle; }
            tbody { display: table-row-group; vertical-align: middle; }
            tfoot { display: table-footer-group; vertical-align: middle; }
            tr { display: table-row; vertical-align: inherit; }
            table > tr { vertical-align: middle; }
            td, th { display: table-cell; vertical-align: inherit; padding: 1px; }

            u, ins {
                text-decoration-line: underline;
            }

            s, strike, del {
                text-decoration-line: line-through;
            }

            /* #2357: a link in content whose styles are isolated
               (`isolate_styles`, an `HtmlView`) gets the browser's link style,
               Chrome's `a:-webkit-any-link` rule with `-webkit-link`'s colour:
               no app sheet reaches it there to say otherwise, and the same
               content on the web is styled by the browser's own sheet. Scoped
               to isolated content so that an app's own links are unchanged. */
            [rinch-style-isolated] a[href] {
                color: #0000ee;
                text-decoration-line: underline;
                cursor: pointer;
            }

            /* And the browser's keyboard focus ring there (#2357 review):
               Chrome's UA `:focus-visible { outline: auto 1px
               -webkit-focus-ring-color }`. A theme's `:focus-visible` rule
               no longer reaches isolated content, so without this a
               keyboard-focused link in mail showed no ring at all. `auto` is
               drawn solid here; the colour is Chrome's ring colour on a
               light page. */
            [rinch-style-isolated] :focus-visible {
                outline: auto 1px #101010;
            }

            /* `svg` is here for the same reason `img` is: in a browser it is an
               inline **replaced** element — an atomic inline — and `inline-block`
               is the model rinch already uses for one. Stylo gives an unknown
               element `display: inline`, and a `display: inline` element that is
               IFC content owns no box at all (`is_flowed_inline_element`, #635),
               so a bare `<svg>` measured 0x0 and painted nothing wherever it was
               flowed: `<div>Save<svg/></div>` was already blank before #592.
               #592 widened that to every `inline-block` — a `<button>` with an
               icon, an icon-only Tooltip/Popover/HoverCard/DropdownMenu target —
               because an inline-block's interior stopped being a Taffy flex
               container, which had been blockifying the svg into a flex item and
               sizing it from its declared width/height by accident. */
            img, input, button, select, textarea, svg {
                display: inline-block;
            }

            /* Chrome's UA sheet: an iframe's 2px inset border (#1173). It sits
               outside its 300x150 default object size, so a bare iframe
               measures 304x154 there. */
            iframe {
                border: 2px inset;
            }

            /* The text controls' own box and font (issue #1194). Every value is
               Chrome 153's, measured with `getComputedStyle` under a parent
               declaring `font: italic bold 20px/40px serif`, letter- and
               word-spacing, `text-transform: uppercase` and `text-align:
               right` — so each one here is a value the control does *not*
               inherit. Chrome writes the font as `-webkit-small-control`,
               which computes `normal 400 13.3333px/normal`, family Arial for an
               `<input>` and monospace for a `<textarea>` and the date/time
               inputs. `white-space` and `overflow-wrap` still inherit on an
               `<input>` and are reset on a `<textarea>`.

               With #1177 a control's width is its font's average character
               width times `size`/`cols`, so the font is not cosmetic: a raw
               input under a 16px serif body is 158px wide in Chrome, from its
               own 13.3333px Arial. The rinch theme's `font-family: inherit` on
               form controls still wins (an author rule), and keeps the size,
               as it does in Chrome under the same sheet.

               Cascade rules, so an author declaration beats every one of them —
               except `overflow` on an `<input>`, which Chrome forces to `clip`
               with `!important` (an author `overflow: auto` still computes
               `clip`), and not on a checkbox, radio or range. A textarea's
               `overflow: auto` is not a rule at all: Chrome computes `visible`
               on one as `auto` after the cascade, whoever declared it, and
               rinch does the same in `apply_stylo_styles_to_taffy` — which
               covers the default too, so a UA `overflow: auto` here would be
               dead.

               The box rule covers the text states and the date/time family.
               The button types (`submit`, `reset`, `button`) and `color` carry
               padding and borders of their own in Chrome that rinch does not
               model, and keep none here; `<button>` and `<select>` are not
               touched by the font rule (#1194 is about the text controls). */
            input, textarea {
                font-style: normal;
                font-weight: normal;
                font-size: 13.333333px;
                line-height: normal;
                letter-spacing: normal;
                word-spacing: normal;
                text-transform: none;
                text-indent: 0;
                text-align: start;
            }

            input {
                font-family: Arial;
                padding: 1px 2px;
                border: 2px inset rgb(118, 118, 118);
            }

            input:is([type=checkbox i], [type=radio i], [type=range i], [type=file i],
                     [type=image i], [type=hidden i], [type=submit i], [type=reset i],
                     [type=button i], [type=color i]) {
                padding: 0;
                border: 0 none;
            }

            input:is([type=date i], [type=month i], [type=week i], [type=time i],
                     [type=datetime-local i]) {
                font-family: monospace;
                padding: 0;
                padding-inline-start: 1px;
            }

            input:not([type=checkbox i], [type=radio i], [type=range i]) {
                overflow: clip !important;
            }

            textarea {
                font-family: monospace;
                padding: 2px;
                border: 1px solid rgb(118, 118, 118);
                white-space: pre-wrap;
                overflow-wrap: break-word;
            }

            /* A closed <select> shows the selected option's label (painted by the
               backend) plus a dropdown arrow — its <option>/<optgroup> children are
               not laid out, so its size comes from its widest option label,
               answered as its content size by a Taffy measure (issue #1098,
               #1129: author `width`/`min-*`/`max-*` apply to it as to any box's).
               Chrome 153's values,
               measured: no padding and no `min-width` — the label inset and the
               arrow box are the control's own inner box, kept inside any author
               padding (`select::SELECT_ARROW_BOX`) — a 1px grey border, and a
               line-height forced to `normal`, which an author declaration does
               not move (`!important` from the UA origin outranks every author
               declaration, important ones included). `overflow: clip
               !important` is Chrome 155's computed value whatever the author
               declares (`auto`, `scroll` and `hidden` all compute `clip`): a
               clip box is no scroll container, so as a flex or grid item its
               automatic minimum size is its label width (#1129). The
               interactive popup is drawn by the app/shell layer (issue #121). */
            option, optgroup {
                display: none;
            }

            /* A browser renders no child of a text control or of a replaced
               element (#1178, #1288). A `<textarea>`'s text children are its
               default value (`form_control::control_value`) and an `<input>`
               is void, so only the DOM can put an element in one; a canvas's
               children are fallback content, a video's `<source>`/`<track>`,
               an iframe's ignored. Text and non-atomic inline children leave
               the element hollow (#1159, #1173); an **element** child gets no
               box at all here, so a block, atomic-inline or out-of-flow child
               is neither laid out (where it replaced the element's measure:
               a Taffy node with children never calls one) nor painted nor hit.
               `!important` so an author `display` cannot bring it back.
               Chrome still lets canvas fallback content take focus by Tab;
               rinch does not (#1294). Spelled as a plain selector list, not
               `:is(...)`, which cost ~1.2k instructions per element cascade.
               Chrome reports such a child's computed `display` as `block`
               (it has no box either way); rinch reports `none`. */
            textarea > *, input > *, canvas > *, video > *, iframe > * {
                display: none !important;
            }

            /* The controls Chrome 156 sizes as border boxes (`box-sizing`,
               read since #1278; every other element is `content-box`, the
               initial value, and `table` is above). */
            select, button, meter, progress,
            input:is([type=button i], [type=submit i], [type=reset i],
                     [type=checkbox i], [type=radio i], [type=color i],
                     [type=search i]) {
                box-sizing: border-box;
            }

            select {
                padding: 0;
                border: 1px solid rgb(118, 118, 118);
                line-height: normal !important;
                white-space: nowrap;
                overflow: clip !important;
            }

            /* Default list indentation (matches browser default).

               `menu` and `dir` are here, and in every list rule below, because
               Chrome 150 gives them **exactly** `ul`'s treatment — measured:
               `display: block`, `margin-block: 1em`, `padding-left: 40px`, and
               the nested-list zero in both directions (a `<menu>` inside a
               `<ul>` and a `<ul>` inside a `<menu>` are both 0). `dir` is
               obsolete in HTML and `menu` is rare, but rinch named neither tag
               in any rule at all, so both were `display: inline` — a silent
               desktop/web divergence for one token per rule. */
            ul, ol, menu, dir {
                padding-inline-start: 40px;
            }

            /* The list marker `resolve_list_marker` generates (#1356), a
               `<rinch-marker>` element. A browser's `::marker` takes only a
               few properties and no rule for the item's children reaches it;
               this one is an element in the tree, which no `span` or other
               element-name rule matches. What a universal rule (`li *`,
               `#t > *`), or a rule naming `rinch-marker` itself, could set on it
               is reset here with `!important`: its box, font, colour,
               visibility, opacity, background, outline, shadows and filter,
               so it takes the item's font, colour and visibility and paints
               nothing else. A property not listed here (`text-decoration`,
               `cursor`, …) such a rule does still reach. It is never
               positioned: an `outside` marker is a static block here, painted
               and clipped in its item's flow as a `::marker` is, and only its
               Taffy box is out of flow (`taffy_style_from_computed`), placed by
               `crate::list_marker` beside the item's first line, in the list's
               padding; an `inside` one stays inline content at the start of the
               item. */
            [rinch-list-marker] {
                font: inherit !important;
                color: inherit !important;
                visibility: inherit !important;
                opacity: 1 !important;
                background: none !important;
                outline: none !important;
                text-shadow: none !important;
                box-shadow: none !important;
                filter: none !important;
                letter-spacing: inherit !important;
                word-spacing: inherit !important;
                text-transform: none !important;
                margin: 0 !important;
                padding: 0 !important;
                border: 0 !important;
                float: none !important;
                transform: none !important;
                white-space: pre !important;
                text-indent: 0 !important;
                vertical-align: baseline !important;
                position: static !important;
            }
            [rinch-list-marker="inside"] {
                display: inline !important;
            }
            [rinch-list-marker="outside"] {
                display: block !important;
                width: auto !important;
                height: auto !important;
                min-width: 0 !important;
                min-height: 0 !important;
                max-width: none !important;
                max-height: none !important;
            }

            /* Default marker shape (#725): Chrome's own html.css rules,
               verbatim. `:is()` matches in this Stylo. An `ol` counts as a
               nesting level, so measured in Chrome 153 (`getComputedStyle`):
               `ul` disc, `ul ul` circle, `ul ul ul` square, `ol > li > ul`
               circle, `ol ol ul` and `ul ol ul` square, `menu` disc. Only
               disc / circle / square / decimal are drawn as such
               (`resolve_list_marker`); any other keyword still draws *a*
               marker (the old bullet/number fallback) rather than none. A
               `menu`/`dir` item gets no marker yet (#1370). */
            ul {
                list-style-type: disc;
            }
            ol {
                list-style-type: decimal;
            }
            menu, dir {
                list-style-type: disc;
            }
            :is(dir, menu, ol, ul) :is(dir, menu, ul) {
                list-style-type: circle;
            }
            :is(dir, menu, ol, ul) :is(dir, menu, ol, ul) :is(dir, menu, ul) {
                list-style-type: square;
            }

            /* The block-level default margins, from the HTML Standard's
               rendering section and measured in Chrome 150 (issue #674).
               rinch had the list *indentation* above but none of the spacing,
               so runs of `<p>` butted together and lists sat flush against
               their neighbours — while `rinch-web`, running on the browser's
               own UA sheet, spaced them. Same divergence class as #627.

               `1em`, and an `em` in `margin` resolves against the element's
               **own** computed font-size: a `<p>` in a 20px container carries
               20px of margin, not 16. Invisible at the default root size,
               where 1em is exactly 16px — `ua_block_defaults_tests` samples
               off that fixed point with a 20px container throughout. */
            p, blockquote, figure, ul, ol, menu, dir, pre {
                margin-block: 1em;
            }

            blockquote, figure {
                margin-inline: 40px;
            }

            dd {
                margin-inline-start: 40px;
            }

            /* A list nested in a list carries **no** block margin — Chrome's
               own rule, spelled the same way, and a *descendant* combinator,
               not a child one: measured, a `<ul>` inside `<li>` inside `<ul>`
               (a grandchild) computes 0. Without it every nesting level of a
               bulleted list would add 2em of dead space.

               `:is()` rather than the sixteen pairs written out. Verified to
               match in this Stylo build before it was used here — rinch's
               selector surface has real gaps (`:has()` is silently dropped, see
               `docs/src/guide/theming.md`), so a selector functional
               pseudo-class is not something to assume. */
            :is(ul, ol, menu, dir) :is(ul, ol, menu, dir) {
                margin-block: 0;
            }

            /* Preserving whitespace is the entire point of `<pre>`, and rinch
               honours `white-space: pre` in the IFC already (`ifc.rs` maps it
               to parley's `WhiteSpaceCollapse::Preserve` and drops the wrap
               width) — the UA sheet simply never asked for it, so a bare
               `<pre>` collapsed its runs of spaces and its newlines onto one
               line. This is a real rule, not a rule that pretends: measured,
               `<pre>a  b\nc</pre>` lays out as **two** lines with it and one
               without. */
            pre {
                white-space: pre;
            }

            /* Monospace belongs in the UA sheet, not only in the theme.
               `rinch-theme` ships `code, pre, kbd, samp { font-family:
               var(--rinch-font-family-monospace) }`, so a themed build was
               already right and a **theme-less** one computed `serif` for a
               bare `<code>`. An author declaration still wins, so this changes
               nothing where the theme is loaded.

               rinch does **not** reproduce Chrome's monospace font-size quirk:
               Chrome renders a `medium`-sized monospace element at 13px rather
               than 16px (measured: a bare `<code>` is 13px, and 16px once an
               ancestor declares a size). That is a font-preference behaviour,
               not a stylesheet line, and nothing in rinch carries a per-family
               default size — so rinch's `<code>` stays at the inherited size.
               Deliberate, and the reason no fixture here pins 13px. */
            code, kbd, samp, pre {
                font-family: monospace;
            }

            /* rinch's own default, not Chrome's (Chrome's UA sheet sets no
               `user-select`): an app's text is unselectable unless something
               says `text` (`auto` at the root resolves to not selectable), and
               code is the text a user most often wants to copy. A UA rule, so
               any author rule or inline style overrides it per element
               (#2231; it was patched on by tag after the cascade before, which
               only an inline style could beat). */
            code, kbd, samp, pre {
                user-select: text;
            }

            /* A draggable element is not selectable, as in Chrome 158
               (measured, #2247): `<span draggable="true">` inside
               `user-select: text` computes `none`, and so does its
               descendants' `auto`; `draggable="TRUE"` too (an enumerated
               attribute, ASCII case-insensitive), while `draggable=""`,
               `"false"` and `"auto"` stay `text`. An author's `user-select`
               on the element wins, as it does in Chrome, so this is a UA rule
               (#2231). A selection dragged across a draggable inline in
               selectable text leaves its text out. */
            [draggable="true" i] {
                user-select: none;
            }

            /* `<hr>` rendered *nothing* before this (issue #674): the
               `* { border-width: 0 }` reset at the top of this sheet — which is
               here to undo Stylo's `medium` initial — applied to `<hr>` too,
               and nothing put it back, so it was a zero-height box with no
               border. The `hr` selector's specificity beats `*`, so this wins
               wherever it is placed in the sheet.

               Every value is Chrome 150's, measured. Two of them are easy to
               get subtly wrong:

               - **`color: gray`, not `border-color: gray`.** The border colour
                 is `currentcolor`; the UA sheet colours the *element*. Measured:
                 `<hr style="color: red">` computes a red border in Chrome, which
                 `an_authored_color_repaints_the_hr_border` pins. Writing
                 `border-color` instead would sit on the fixed point — identical
                 for every `<hr>` that does not declare a `color`.
               - **`margin-inline: auto`.** With `width: auto` it resolves to 0
                 and is invisible; give the rule a width and it centres
                 (`<hr style="width: 100px">` measures margin-left = margin-right
                 = 331px in a 762px body).

               `border-style: inset` is the spec's word and Stylo parses it, but
               rinch's `border_style_from_stylo` maps `groove`/`ridge`/`inset`/
               `outset` to `Solid` — a pre-existing mapping this change does not
               touch. So the *computed* box matches Chrome exactly (1px on each
               side, height 0, total 2px) while the paint is a flat grey rule
               rather than Chrome's shaded one. */
            hr {
                color: gray;
                border-style: inset;
                border-width: 1px;
                margin-block: 0.5em;
                margin-inline: auto;
                height: 0;
                overflow: hidden;
            }

            /* Chrome computes `smaller` as a 1.2 divisor in this range:
               13.3333px from a 16px parent, 16.6667px from a 20px one, and it
               compounds through nesting (a `<small>` in a `<small>` is
               11.1111px). Stylo implements the keyword — verified before it was
               used here, by declaring `font-size: smaller` as an author style
               and reading back 16.6667 from a 20px parent — so this is the
               keyword rather than the `0.83em` approximation the audit
               suggested, which would have given 13.28px and missed Chrome by
               0.05px at every level.

               `vertical-align: sub`/`super` is the other half of `<sub>`/`<sup>`
               (issue #724, #674 §5): `ComputedStyle::vertical_align` and its
               `ifc::vertical_align_shift_px` consumer now give it an effect on
               a text run, so the two rules below land it. */
            small, sub, sup {
                font-size: smaller;
            }
            sub {
                vertical-align: sub;
            }
            sup {
                vertical-align: super;
            }

            /* Default body margin - set to 0 for GUI apps */
            /* overflow-y: auto enables viewport scrolling like browsers */
            body {
                margin: 0;
                overflow-y: auto;
            }

            /* A `data-viewport` node is a compositing hole: the game/video frame
               shows through it (paint clears the node's box when it reaches it, #1866,
               unless the node stamps `data-viewport-ready="false"` to say
               nothing will fill the hole yet — issue #186) and a
               pointer landing on it belongs to whatever renders into it, not to
               the rinch UI. That routing is decided by hit-testing the hole, so
               the hole must be HITTABLE — `pointer-events: none` on it makes the
               UI claim the mouse everywhere instead (issue #207). Declaring it
               here also beats a `pointer-events: none` inherited from a HUD root
               (issue #195) while still losing to any author declaration on the
               hole itself, so an app can still opt out. */
            [data-viewport] {
                pointer-events: auto;
                background: transparent;
            }
        "#;

        let url_data = UrlExtraData::from(url::Url::parse("about:ua-stylesheet").unwrap());
        let media = ServoArc::new(self.tree.guard.wrap(MediaList::empty()));

        let stylesheet = Stylesheet::from_str(
            ua_css,
            url_data,
            Origin::UserAgent, // Use UserAgent origin for lowest priority
            media,
            self.tree.guard.clone(),
            None, // stylesheet_loader
            None, // error_reporter
            QuirksMode::NoQuirks,
            AllowImportRules::No,
        );

        let doc_stylesheet = DocumentStyleSheet(ServoArc::new(stylesheet));
        let guard = self.tree.guard.read();
        self.stylist.append_stylesheet(doc_stylesheet, &guard);
        self.stylist
            .force_stylesheet_origins_dirty(Origin::UserAgent.into());
    }

    /// Mark a node and its ancestors as needing layout.
    fn mark_dirty_up(&mut self, node_id: RawNodeId, flags: DirtyFlags) {
        let mut current = Some(node_id);
        while let Some(id) = current {
            if let Some(node) = self.tree.nodes.get_mut(id) {
                node.dirty.insert(flags);
                current = node.parent;
            } else {
                break;
            }
        }
    }

    /// Push a node to the dirty list with layout+paint flags.
    fn push_dirty(&mut self, node_id: RawNodeId) {
        self.push_dirty_flags(node_id, DirtyFlags::LAYOUT | DirtyFlags::PAINT);
    }

    /// Push a node to the dirty list with specific flags.
    pub(crate) fn push_dirty_flags(&mut self, node_id: RawNodeId, flags: DirtyFlags) {
        if self.tree.contains(node_id) {
            self.tree.nodes[node_id].dirty.insert(flags);
            self.tree.push_dirty(node_id);
            if flags.contains(DirtyFlags::LAYOUT) {
                // Don't set layout_dirty here — it's set by:
                // 1. apply_stylo_styles_to_taffy() when Taffy style actually changes
                // 2. Structural changes (append_child, remove_child, etc.)
                // This avoids full Taffy recompute for paint-only changes like transform.
                self.mark_dirty_up(node_id, DirtyFlags::LAYOUT);
            }
        }
    }

    /// Rebuild the node's presentational hints (#684) after a write or
    /// removal of attribute `name`; a no-op for any attribute or element HTML
    /// maps nothing for. The restyle that re-reads them is
    /// `note_attribute_change`'s.
    pub(crate) fn sync_presentational_hints(&mut self, node_id: RawNodeId, name: &str) {
        let node = &self.tree.nodes[node_id];
        let Some(tag) = node.tag() else {
            return;
        };
        // A cell's spans are read when its table is placed (`table_layout`),
        // which nothing else owes it when only they change.
        if matches!(tag, "td" | "th")
            && matches!(name, "colspan" | "rowspan")
            && let Some(parent) = node.parent
        {
            self.note_table_children_changed(parent);
            return;
        }
        let node = &self.tree.nodes[node_id];
        let Some(tag) = node.tag() else {
            return;
        };
        let replaced = crate::replaced::maps_dimension_attributes(tag);
        if !(replaced && matches!(name, "width" | "height"))
            && !crate::legacy_hints::maps_attribute(tag, name)
        {
            return;
        }
        let mut css = crate::legacy_hints::hints_css(node).unwrap_or_default();
        if replaced && let Some(dims) = crate::replaced::dimension_hints_css(node) {
            css.push_str(&dims);
        }
        let hints = (!css.is_empty()).then(|| {
            self.tree
                .declaration_blocks
                .get_or_parse(&css, &self.tree.guard)
        });
        self.tree.nodes[node_id].presentational_hints = hints;
    }

    /// Cache a parsed inline `style` block on the node for Stylo's next
    /// cascade of it: the document's one block for that text
    /// (`NodeTree::declaration_blocks`), so equal inline styles share it.
    pub(crate) fn cache_inline_style(
        &mut self,
        node_id: RawNodeId,
        block: ServoArc<Locked<PropertyDeclarationBlock>>,
    ) {
        self.tree.nodes[node_id].style_attribute_cache = Some(block);
        // The rule node the last match built names the old block (#2571).
        self.tree.nodes[node_id].inline_style_unmatched.set(true);
    }

    /// Mark a node and its entire subtree as paint-dirty for removal.
    ///
    /// Used before removing nodes so the dirty region includes the old layout
    /// positions, ensuring borders, backgrounds, and other visuals are cleared.
    /// Saves the absolute rect of each node because the nodes will be deleted
    /// from the tree before `compute_dirty_region` runs.
    pub(crate) fn mark_subtree_paint_dirty(&mut self, node_id: RawNodeId) {
        // The range of a scroll container above the subtree may shrink with
        // it gone, moving that container's bars with nothing of its own
        // dirty (`paint::bar_watch_scrollers`). Its root's parent only: the
        // boxes below leave with it.
        if let Some(parent) = self.tree.get(node_id).and_then(|n| n.parent) {
            self.tree.damage.bar_check_parents.push(parent);
        }
        // The scroll ranges' kept walks drop what they recorded of it, and
        // the walks of the scroll containers in it (#2054): put back, it is
        // recorded again where it is.
        self.tree
            .out_of_flow
            .deep_overflow
            .forget_detached(&self.tree, node_id);
        self.mark_subtree_paint_dirty_below(node_id);
    }

    /// [`Self::mark_subtree_paint_dirty`]'s walk.
    fn mark_subtree_paint_dirty_below(&mut self, node_id: RawNodeId) {
        if self.tree.contains(node_id) {
            // Save the rect the node's pixels are in before it leaves the
            // tree: compute_dirty_region won't be able to reach it after.
            //
            // That is the rect it was last *painted* in, with the ink it was
            // painted with (`previous_painted_rect`): not the box it is removed
            // from, which after a move since the last paint was never drawn,
            // and not its bare border box, which leaves an outset
            // `box-shadow` or `outline` behind. Placed from the painted state
            // of its whole chain, so a child removed after its parent moved
            // is cleared where it was drawn, and a transformed subtree leaves
            // no trail (#203).
            let painted = crate::paint::previous_painted_rect(&self.tree, node_id, 1.0);
            let r = match painted {
                Some(r) => Some(r),
                // Never painted since it was created (or removed): nothing of
                // it is on screen. Its current box is recorded anyway, as
                // before — over-repaint at worst, for a node a full repaint
                // drew without a paint ever consuming it.
                None if self.tree.nodes[node_id].painted.is_none() => {
                    let node = &self.tree.nodes[node_id];
                    (node.layout.width > 0.0 && node.layout.height > 0.0)
                        .then(|| crate::paint::painted_border_box(&self.tree, node_id, 1.0))
                }
                None => None,
            };
            // Only the part its clipping ancestors let through was ever on
            // screen (#909): a row a scroller had clipped away leaves nothing
            // to clear. Asked of the chain as it was painted, which is still
            // in place — the children below are recorded before this node's
            // painted state is forgotten, for the same reason.
            //
            // An ancestor's `filter` that moves pixels spread them past both
            // (#2719): grown by its reach, a clip below it included.
            let spread = crate::paint::filter::ancestor_reach(&self.tree, node_id, 1.0);
            let r = r.map(|r| {
                let mut steps = 1;
                let clip = crate::paint::clip_chain_bounds_counted(
                    &self.tree, node_id, 1.0, true, &mut steps,
                );
                self.tree
                    .perf
                    .add(crate::perf::Counter::RemovalDamageSteps, steps);
                let r = r.inflate(spread, spread);
                match clip {
                    Some(clip) => r.intersect(clip.inflate(spread, spread)),
                    None => r,
                }
            });
            if let Some(r) = r
                && r.width() > 0.0
                && r.height() > 0.0
            {
                self.tree.damage.paint_dirty_removed_rects.push((
                    r.x0,
                    r.y0,
                    r.width(),
                    r.height(),
                ));
            }
            // Children first: their painted rects are summed through this
            // node's painted state, which is forgotten below.
            let children = self.tree.nodes[node_id].children.clone();
            for child_id in children {
                self.mark_subtree_paint_dirty_below(child_id);
            }
            // Its old pixels are accounted for, and after the next paint it
            // has none: a detached node re-inserted later must not carry a
            // painted box it no longer occupies.
            let node = &mut self.tree.nodes[node_id];
            node.painted = None;
            node.prev_layout = node.layout;
            // Its own bars, if it is a scroll container, are forgotten with
            // the rest of its painted state.
            if node.scrolls_x() || node.scrolls_y() {
                self.tree.damage.painted_bars.remove(&node_id);
            }
        }
    }

    /// A node about to move from one parent to another leaves its pixels
    /// where it was painted, under the **old** parent's chain — which is the
    /// last moment that chain can be asked about. Recorded exactly as a
    /// removal records them (`mark_subtree_paint_dirty`), and the subtree's
    /// painted state is forgotten, so nothing later places its old rect along
    /// the new parents (review of #958: a row moved into a clipper had its
    /// old rect cut away by the new parent's clip and ghosted). Returns
    /// whether it did.
    ///
    /// A reorder within one parent pays nothing: the chain is the same. Nor
    /// does a node with no parent, or one that was never painted, which keeps
    /// building a tree (`rsx!` adopting a component site's children out of its
    /// scratch template) free. That is exact because every verb that takes a
    /// subtree out — `remove_node`, `remove_child`, `replace_node` for the node
    /// it displaces, `set_text_content` for the children it orphans,
    /// `set_inner_html` and the pseudo-element pruning for what they free, and
    /// the moves — records its pixels and forgets its painted state
    /// (`mark_subtree_paint_dirty`, #966), so an unpainted root has nothing
    /// painted below it.
    pub(crate) fn record_pixels_left_by_move(
        &mut self,
        child: RawNodeId,
        new_parent: RawNodeId,
    ) -> bool {
        let Some(node) = self.tree.nodes.get_live(child) else {
            return false;
        };
        let moves = node.parent.is_some_and(|old| old != new_parent) && node.painted.is_some();
        if moves {
            self.mark_subtree_paint_dirty(child);
        }
        moves
    }

    /// Mark a node and its entire subtree as paint-dirty for insertion.
    ///
    /// Adds node IDs to `paint_dirty_nodes` so `compute_dirty_region` can
    /// read their rects after layout. Unlike `mark_subtree_paint_dirty`,
    /// this doesn't save absolute rects (the nodes haven't been laid out yet).
    pub(crate) fn mark_subtree_paint_dirty_ids(&mut self, node_id: RawNodeId) {
        if self.tree.contains(node_id) {
            self.tree.damage.paint_dirty_nodes.push(node_id);
            let children = self.tree.nodes[node_id].children.clone();
            for child_id in children {
                self.mark_subtree_paint_dirty_ids(child_id);
            }
        }
    }

    /// Invalidate cached Stylo element data for all descendants of `node_id`.
    /// Used when a parent's class or interaction state changes, since descendant
    /// selectors (e.g. `.parent--active .child`) require descendants to be
    /// re-resolved against the updated ancestor.
    pub(crate) fn invalidate_descendant_styles(&mut self, node_id: RawNodeId) {
        // Collect children first to avoid borrow issues
        let children: Vec<RawNodeId> = self
            .tree
            .nodes
            .get(node_id)
            .map(|n| n.children.clone())
            .unwrap_or_default();

        for child_id in children {
            if let Some(node) = self.tree.nodes.get_live_mut(child_id) {
                // Drop the cached match result so the descendant re-resolves against
                // the new ancestor state (class / attribute).
                node.stylo_element_data.clear();
                // …and mark it paint-dirty: a re-resolved style that isn't repainted
                // leaves the software renderer's dirty-region cache showing the stale
                // pixels (e.g. a dark-mode toggle re-colored the tree but only the
                // toggled node repainted). Layout is driven by the ancestor's LAYOUT
                // flag (set by the caller), so STYLE | PAINT suffices here.
                node.dirty.insert(DirtyFlags::STYLE | DirtyFlags::PAINT);
            }
            self.tree.invalidation.dirty_nodes.insert(child_id);
            // No text layout is dropped here. Text colour and every other input
            // a Parley layout is built from are compared per node when the
            // descendant is re-cascaded (`apply_stylo_styles_to_taffy`, through
            // `ComputedStyle::same_text_layout_inputs`), and only a node whose
            // inputs really changed invalidates its IFC; a `display` or
            // `position` change is structural and the IFC pass's content
            // signature catches it. Dropping every layout under the node here
            // re-shaped all of its text on every hover, class toggle and
            // attribute write, whatever had changed (audit F1.1).
            self.invalidate_descendant_styles(child_id);
        }
    }

    /// Those of `nodes` that are `display: inline` elements with no
    /// background to draw — the ones a tick could give one
    /// ([`Self::settle_ticked_text`]).
    ///
    /// And those that are not a stacking context (#2869,
    /// `ifc::is_static_inline_layer`): an `opacity` tick can make one, whose
    /// range the layout records only when it is built. Each comes with what
    /// it lacked: `(id, no background, no layer)`.
    fn inlines_without_background<'a>(
        &self,
        nodes: impl Iterator<Item = &'a RawNodeId>,
    ) -> Vec<(RawNodeId, bool, bool)> {
        nodes
            .copied()
            .filter_map(|id| {
                let n = self.tree.nodes.get(id)?;
                if n.computed_style.display != crate::computed_style::DisplayValue::Inline {
                    return None;
                }
                let bare = !crate::ifc::has_inline_background(&n.computed_style);
                let flat = !crate::ifc::is_static_inline_layer(&n.computed_style);
                (bare || flat).then_some((id, bare, flat))
            })
            .collect()
    }

    /// The two things a transition or animation tick owes an inline layout it
    /// does not re-measure (#679). A tick writes `computed_style` with no
    /// cascade, and a frame of a colour or an inline background needs no new
    /// layout: paint reads both from the style as it is
    /// (`paint::text::live_colours::LiveColours`, `ifc::inline_background_span`). What paint
    /// cannot do is:
    ///
    /// - **Draw a background the layout has no span for.** One is recorded
    ///   only for an inline element that had a background when the layout was
    ///   built, so an element in `bare_inlines` (it had none before the tick)
    ///   that has one now has its layout rebuilt — once, on the frame the
    ///   background appears.
    /// - **Stop recolouring.** Text whose colour moved is drawn stretch by
    ///   stretch for as long as its layout holds the old brush. So when the
    ///   colour of a node in `colour_done` has stopped moving — its transition
    ///   finished, its animation ended or settled into its fill — the layouts
    ///   that colour is baked into are rebuilt, once, and paint is back on
    ///   their own brushes.
    ///
    /// Neither sets `layout_dirty`: a rebuilt paint layout moves no box.
    fn settle_ticked_text(
        &mut self,
        colour_done: Vec<RawNodeId>,
        bare_inlines: Vec<(RawNodeId, bool, bool)>,
    ) {
        for (id, bare, flat) in bare_inlines {
            if self.tree.nodes.get(id).is_some_and(|n| {
                let cs = &n.computed_style;
                (bare && crate::ifc::has_inline_background(cs))
                    || (flat && crate::ifc::is_static_inline_layer(cs))
            }) {
                self.invalidate_ifc_for_node(id);
            }
        }
        for id in colour_done {
            if self.tree.nodes.contains(id) {
                self.invalidate_text_brushes_for_node(id);
            }
        }
    }

    /// The time, in milliseconds, that CSS transitions and animations read:
    /// when one starts (the cascade), and when [`Self::tick_transitions`] and
    /// [`Self::tick_animations`] sample it.
    ///
    /// Milliseconds since the UNIX epoch on rinch's clock,
    /// [`rinch_core::timer::now`] (#2842), unless a clock was pinned with
    /// [`Self::set_animation_clock_ms`]. That is the wall clock in an app, and
    /// the virtual clock under the test harness (`rinch::testing::TestApp`),
    /// which only `TestApp::advance_time` moves: a transition there is at its
    /// midpoint when half its duration has been advanced, on every run.
    pub fn animation_now_ms(&self) -> f64 {
        if let Some(now) = self.animation_clock_ms {
            return now;
        }
        clock_epoch_ms(rinch_core::timer::now())
    }

    /// Pin the animation clock at `now_ms`, or give it back to rinch's clock
    /// with `None` (#2267).
    ///
    /// While it is pinned, time stands still for this document's transitions
    /// and animations: one started by a cascade starts at the pinned time, and
    /// a tick samples exactly that time, however long the host took between
    /// the two. It moves only by another call, or by
    /// [`Self::advance_animation_clock_ms`]. Tests use it to sample an
    /// animation at an exact time on a loaded machine; a sample read through
    /// the wall clock drifts by however long the host stalled. The shell never
    /// pins it.
    ///
    /// Pin it before the cascade that starts the animations you want to time,
    /// or their start time is the wall clock's and the pinned one is
    /// unrelated to it.
    pub fn set_animation_clock_ms(&mut self, now_ms: Option<f64>) {
        self.animation_clock_ms = now_ms;
    }

    /// Move a pinned animation clock forward by `ms` (see
    /// [`Self::set_animation_clock_ms`]). Every transition and animation on
    /// the document sees the same `ms` pass at its next tick.
    ///
    /// # Panics
    ///
    /// If the clock is not pinned: advancing the wall clock is not something
    /// this can do, and doing nothing would leave a test sampling real time.
    pub fn advance_animation_clock_ms(&mut self, ms: f64) {
        let now = self
            .animation_clock_ms
            .as_mut()
            .expect("advance_animation_clock_ms: the clock is not pinned; call set_animation_clock_ms first");
        *now += ms;
    }

    /// Advance all active CSS transitions by one frame.
    /// Returns true if any transitions are still active (caller should keep polling).
    pub fn tick_transitions(&mut self) -> bool {
        let current_time_ms = self.animation_now_ms();

        // Which nodes are having their *typography* interpolated, read **before**
        // the tick, which removes a transition the moment it completes.
        //
        // A transition writes `computed_style` directly, so none of the cascade's
        // invalidation runs for it — and a `font-size` frame changes no Taffy
        // field of its own, so the loop below cannot notice it either. Left
        // alone, each frame re-wraps the text and then serves the *previous*
        // frame's cached measure back for the box.
        //
        // This is issue #678 arriving by a second route, and #678's own repair
        // is what made it reachable — measured, not reasoned. Before that repair
        // no Taffy compute ran on a typography-only pass at all, so nothing had
        // cached a measure to serve and `transition_tests::a_finished_font_size_
        // transition_reaches_the_inline_layout` was green. With the repair and
        // without this pre-pass, the same fixture comes back 30px tall around
        // 40px text.
        let text_measure_nodes: Vec<RawNodeId> = self
            .tree
            .animations
            .active_transitions
            .iter()
            .filter(|(id, props)| {
                props.keys().any(|p| p.changes_text_measure())
                    // Checked (#723): the keys outlive a node unless every
                    // free goes through `remove_subtree`, which drops them.
                    || (self.tree.get(**id).is_some_and(|n| {
                        n.display_mode == crate::node::DisplayMode::Inline
                    }) && props.keys().any(|p| p.changes_inline_edge()))
                    // An atomic inline's top and bottom margins are its line's
                    // (`ifc::atomic_vertical_margins`): a frame of one moves
                    // the line with no change in the box's own size.
                    || (self.tree.get(**id).is_some_and(|n| n.display_mode.is_atomic_inline())
                        && props.keys().any(|p| {
                            matches!(
                                p,
                                crate::transition::TransitionProperty::MarginTop
                                    | crate::transition::TransitionProperty::MarginBottom
                            )
                        }))
            })
            .map(|(id, _)| *id)
            .collect();

        // Whether each node with a `transform` transition is a containing block
        // for its absolute descendants, read before the tick. Every frame of a
        // transform transition is one (`AnimatableTransform::to_style`), but
        // the frame that finishes it at `none` is not (#415), and those
        // descendants have the box they resolve against baked into their Taffy
        // style — the cascade re-syncs them when a restyle flips the answer,
        // and a tick writes `computed_style` with no cascade.
        let transform_nodes: Vec<(RawNodeId, bool, bool)> = self
            .tree
            .animations
            .active_transitions
            .iter()
            .filter(|(_, props)| {
                props.contains_key(&crate::transition::TransitionProperty::Transform)
            })
            .filter_map(|(id, _)| {
                let node = self.tree.get(*id)?;
                Some((
                    *id,
                    node.establishes_abs_containing_block(),
                    node.establishes_fixed_containing_block(),
                ))
            })
            .collect();

        // What the tick owes text it does not re-measure (#679): see
        // `settle_ticked_text`. Read before the tick, like the rest.
        let colour_nodes: Vec<RawNodeId> = self
            .tree
            .animations
            .active_transitions
            .iter()
            .filter(|(_, props)| props.contains_key(&crate::transition::TransitionProperty::Color))
            .map(|(id, _)| *id)
            .collect();
        let bare_inlines =
            self.inlines_without_background(self.tree.animations.active_transitions.keys());

        let any_active = crate::transition::tick_transitions(&mut self.tree, current_time_ms);

        let colour_done: Vec<RawNodeId> = colour_nodes
            .into_iter()
            .filter(|id| {
                self.tree
                    .animations
                    .active_transitions
                    .get(id)
                    .is_none_or(|props| {
                        !props.contains_key(&crate::transition::TransitionProperty::Color)
                    })
            })
            .collect();
        self.settle_ticked_text(colour_done, bare_inlines);

        let mut resync_absolutes = Vec::new();
        for (node_id, was, was_fixed) in transform_nodes {
            if self
                .tree
                .get(node_id)
                .is_some_and(|n| n.establishes_abs_containing_block() != was)
            {
                self.collect_absolute_descendants(node_id, &mut resync_absolutes);
            }
            // …and its fixed ones, whose containing block it is or stops
            // being (#1372).
            if self
                .tree
                .get(node_id)
                .is_some_and(|n| n.establishes_fixed_containing_block() != was_fixed)
            {
                self.resync_fixed_descendants(node_id, &mut resync_absolutes);
            }
        }
        if !resync_absolutes.is_empty() {
            // As in the cascade's twin — a
            // position-only box has the same Taffy style under either
            // containing block and is moved by the read-back alone.
            self.tree.invalidation.layout_dirty = true;
            self.tree
                .invalidation
                .style_dirty_nodes
                .extend(resync_absolutes);
            self.apply_stylo_styles_to_taffy();
        }

        for node_id in text_measure_nodes {
            self.invalidate_text_measure_for_node(node_id);
            // The box has to be measured again, and no Taffy style changed.
            self.tree.invalidation.layout_dirty = true;
        }

        // For layout-affecting transitions, we need to re-sync Taffy styles
        // from the updated computed_style values.
        // Collect nodes that had LAYOUT dirty set by tick_transitions.
        let layout_dirty: Vec<RawNodeId> = self
            .tree
            .animations
            .active_transitions
            .keys()
            .copied()
            .chain(
                // Also check nodes that just had transitions complete
                self.tree.invalidation.dirty_nodes.iter().copied(),
            )
            .collect();

        for node_id in layout_dirty {
            // Skip root and html nodes — their Taffy styles are manually set
            // during NodeTree construction and must not be overwritten from
            // computed_style (which has default width:auto instead of 100%).
            if node_id == self.tree.root_id || node_id == self.tree.html_id {
                continue;
            }
            if !self.tree.contains(node_id) {
                continue;
            }
            let node = &self.tree.nodes[node_id];
            if !node.dirty.contains(DirtyFlags::LAYOUT) {
                continue;
            }
            if let Some(taffy_id) = node.taffy_id {
                let mut taffy_style = self.taffy_style_from_computed(node_id);

                // HTML element must fill the viewport and clip horizontal overflow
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

                // Body node needs the same overrides as apply_stylo_styles_to_taffy
                if node_id == self.tree.body_id {
                    crate::node::body_taffy_overrides(&mut taffy_style);
                }

                // Same as apply_stylo_styles_to_taffy: an out-of-flow box
                // whose containing block is not its Taffy parent is sized from
                // that containing block. Rebuilding the style from the computed
                // values drops the override, so a transition/animation frame on
                // a `position: fixed` (or absolute, #204/#386) node used to
                // collapse it back onto its parent's box.
                crate::out_of_flow::bake_at_style_site(&mut self.tree, node_id, &mut taffy_style);
                let node = &self.tree.nodes[node_id];

                // Collapsed block (virtualized contenteditable): keep the
                // estimated height apply_stylo_styles_to_taffy would have set.
                if let Some(est_h) = node.estimated_height {
                    taffy_style.size.height = taffy::Dimension::length(est_h);
                }

                // A `display: contents` wrapper's Taffy style belongs to
                // `sync_display_contents`, as in `apply_stylo_styles_to_taffy`;
                // rebuilding it from the computed values would give the wrapper
                // a `Display::Flex` box of its own.
                if node.taffy_style_owned_by_contents_splice() {
                    taffy_style = crate::node::display_contents_taffy_style();
                }

                // Only call set_style if the Taffy style actually changed.
                // set_style() internally calls mark_dirty() which propagates up
                // the entire ancestor chain — unconditional calls here were causing
                // 70%+ of Taffy nodes to lose their cache on every frame with
                // active transitions, even when only paint-only properties changed.
                // A `Calc` is compared resolved, as it is stored (#767; see
                // `taffy_style_for_compare`).
                let compared = self.taffy_style_for_compare(node_id, taffy_id, &taffy_style);
                let taffy_style_changed = match self.tree.taffy.style(taffy_id) {
                    Ok(old_taffy_style) => {
                        old_taffy_style != compared.as_ref().unwrap_or(&taffy_style)
                    }
                    // No style to compare against: treat it as changed, which is
                    // what the `else` arm this replaced did.
                    Err(_) => true,
                };
                if taffy_style_changed {
                    let _ = self.tree.taffy.set_style(taffy_id, taffy_style);
                    self.tree.invalidation.layout_dirty = true;
                    // The twin of the cascade's call in
                    // `apply_stylo_styles_to_taffy`, and it has to be here for
                    // the same reason: a Taffy style change reaches this node's
                    // own box through the compute, but not through an atomic
                    // inline sitting between it and the compute root — that box
                    // is detached from its parent's child list (#661).
                    //
                    // The tick pre-passes above do **not** cover this. They fire
                    // only for `changes_text_measure()` properties, so an
                    // ordinary `transition: width` on a box inside an
                    // `inline-block` used to set `layout_dirty`, run a compute,
                    // and leave the `inline-block` at `50x10` against a `300x10`
                    // oracle — #661's symptom, on the one path that reaches it
                    // without the cascade.
                    self.mark_atomic_inline_dirty(node_id);
                }
                // A text-entry control's content height follows its line
                // height, which a `font-size` or `line-height` frame moves
                // without moving the Taffy style (#297).
                if crate::form_control::sync_form_control_measure(
                    &mut self.tree,
                    &mut self.font_cx,
                    &mut self.layout_cx,
                    node_id,
                ) {
                    self.tree.invalidation.layout_dirty = true;
                    self.mark_atomic_inline_dirty(node_id);
                }
            }
        }

        any_active
    }

    /// Advance all active CSS animations by one frame.
    /// Returns true if any **running** animation is still active (caller should
    /// keep polling). A paused one, and a finished one, is kept but not
    /// counted (#763, #782, #783) — see [`crate::animation::tick_animations`].
    /// The node of one that finishes on this tick without a forwards fill is
    /// restyled at the next resolve, which puts its cascaded values back.
    pub fn tick_animations(&mut self) -> bool {
        let current_time_ms = self.animation_now_ms();

        // The animation twin of the pre-pass in `tick_transitions` — same reason,
        // same issue (#678). An animation's property set lives in its keyframes
        // rather than in a map key, so the question is asked of those.
        //
        // Only of animations a tick can move (#763, #782). A paused animation's
        // sample and a settled fill are constant: the cascade that wrote them
        // invalidated the measure (see `animated_text_measure` in
        // `apply_stylo_styles_to_taffy` and `restart_animations_in_subtree`) —
        // which is the whole of the guarantee, so a hole in *that*
        // invalidation is a freeze nothing later repairs, as #784 was until the
        // `ifc.rs` repair beside it,
        // and re-measuring on every tick would set `layout_dirty` every tick —
        // which the desktop wake and the Android loop both read as a frame owed.
        // A filling animation that has *not* settled is still asked: the tick
        // below is the one that writes its fill.
        let text_measure_nodes: Vec<RawNodeId> = self
            .tree
            .animations
            .active_animations
            .iter()
            .filter(|(id, anims)| {
                // Checked, as the transition twin is (#723).
                let inline = self
                    .tree
                    .get(**id)
                    .is_some_and(|n| n.display_mode == crate::node::DisplayMode::Inline);
                anims.iter().any(|a| {
                    !a.is_paused()
                        && !a.settled
                        && (a.changes_text_measure() || (inline && a.changes_inline_edge()))
                })
            })
            .map(|(id, _)| *id)
            .collect();

        // The animation twin of the colour bookkeeping in `tick_transitions`
        // (#679): an animation a tick can still move, with a `color` stop.
        let moving_colour = |anims: &[crate::animation::ActiveAnimation]| {
            anims.iter().any(|a| {
                !a.is_paused()
                    && !a.settled
                    && a.animates(crate::transition::TransitionProperty::Color)
            })
        };
        let colour_nodes: Vec<RawNodeId> = self
            .tree
            .animations
            .active_animations
            .iter()
            .filter(|(_, anims)| moving_colour(anims))
            .map(|(id, _)| *id)
            .collect();
        let bare_inlines =
            self.inlines_without_background(self.tree.animations.active_animations.keys());

        let any_active = crate::animation::tick_animations(&mut self.tree, current_time_ms);

        // An animation without a forwards fill that finished on this tick left
        // its last sample in `computed_style` (#783): restyle its node, so the
        // cascaded values come back in the frame that shows the end. A
        // generated `::before`/`::after` box is styled by its originator's
        // cascade, so that is the one marked. The cascade clears the list.
        for i in 0..self.tree.animations.ended_animations.len() {
            let id = self.tree.animations.ended_animations[i];
            let Some(node) = self.tree.nodes.get(id) else {
                continue;
            };
            let target = if node.is_pseudo_element {
                node.parent
            } else {
                Some(id)
            };
            if let Some(target) = target {
                self.mark_restyle(target, false);
            }
        }

        let colour_done: Vec<RawNodeId> = colour_nodes
            .into_iter()
            .filter(|id| {
                self.tree
                    .animations
                    .active_animations
                    .get(id)
                    .is_none_or(|anims| !moving_colour(anims))
            })
            .collect();
        self.settle_ticked_text(colour_done, bare_inlines);

        for node_id in text_measure_nodes {
            self.invalidate_text_measure_for_node(node_id);
            self.tree.invalidation.layout_dirty = true;
        }

        // For layout-affecting animations, re-sync Taffy styles.
        let layout_dirty: Vec<RawNodeId> = self
            .tree
            .animations
            .active_animations
            .keys()
            .copied()
            .chain(self.tree.invalidation.dirty_nodes.iter().copied())
            .collect();

        for node_id in layout_dirty {
            if node_id == self.tree.root_id || node_id == self.tree.html_id {
                continue;
            }
            if !self.tree.contains(node_id) {
                continue;
            }
            let node = &self.tree.nodes[node_id];
            if !node.dirty.contains(DirtyFlags::LAYOUT) {
                continue;
            }
            if let Some(taffy_id) = node.taffy_id {
                let mut taffy_style = self.taffy_style_from_computed(node_id);

                // Body node needs the same overrides as apply_stylo_styles_to_taffy
                if node_id == self.tree.body_id {
                    crate::node::body_taffy_overrides(&mut taffy_style);
                }

                // Same as apply_stylo_styles_to_taffy: an out-of-flow box
                // whose containing block is not its Taffy parent is sized from
                // that containing block. Rebuilding the style from the computed
                // values drops the override, so a transition/animation frame on
                // a `position: fixed` (or absolute, #204/#386) node used to
                // collapse it back onto its parent's box.
                crate::out_of_flow::bake_at_style_site(&mut self.tree, node_id, &mut taffy_style);
                let node = &self.tree.nodes[node_id];

                // Collapsed block (virtualized contenteditable): keep the
                // estimated height apply_stylo_styles_to_taffy would have set.
                if let Some(est_h) = node.estimated_height {
                    taffy_style.size.height = taffy::Dimension::length(est_h);
                }

                // Same ownership rule as `tick_transitions`.
                if node.taffy_style_owned_by_contents_splice() {
                    taffy_style = crate::node::display_contents_taffy_style();
                }

                // A `Calc` is compared resolved, as it is stored (#767; see
                // `taffy_style_for_compare`).
                let compared = self.taffy_style_for_compare(node_id, taffy_id, &taffy_style);
                let taffy_style_changed = match self.tree.taffy.style(taffy_id) {
                    Ok(old_taffy_style) => {
                        old_taffy_style != compared.as_ref().unwrap_or(&taffy_style)
                    }
                    // No style to compare against: treat it as changed, which is
                    // what the `else` arm this replaced did.
                    Err(_) => true,
                };
                if taffy_style_changed {
                    let _ = self.tree.taffy.set_style(taffy_id, taffy_style);
                    self.tree.invalidation.layout_dirty = true;
                    // Same atomic-inline hazard as `tick_transitions`, and the
                    // pre-pass above covers it no better here: an animated
                    // `width` on a box inside an `inline-block` leaves that box
                    // frozen without this (#661).
                    self.mark_atomic_inline_dirty(node_id);
                }
                // A text-entry control's content height follows its line
                // height, which a `font-size` or `line-height` frame moves
                // without moving the Taffy style (#297).
                if crate::form_control::sync_form_control_measure(
                    &mut self.tree,
                    &mut self.font_cx,
                    &mut self.layout_cx,
                    node_id,
                ) {
                    self.tree.invalidation.layout_dirty = true;
                    self.mark_atomic_inline_dirty(node_id);
                }
            }
        }

        any_active
    }

    /// Make `<img>` `node_id`'s measure context say what its placeholder is
    /// owed (#2309, [`crate::img_placeholder`]): its shaped alt text
    /// ([`AltText`]) while it is a placeholder with alt, and no natural size
    /// while the cache holds no picture for its `src` (removed, emptied,
    /// failed, or another source still loading: the old picture's size
    /// stayed before). Answers whether the context changed; it then queues
    /// the node for layout and paint itself. A change of what is drawn alone
    /// (a sized one's load failed) is the caller's to mark for paint; a
    /// restyle (the escape hatch toggled) marks it already.
    ///
    /// [`AltText`]: crate::img_placeholder::AltText
    pub(crate) fn sync_img_placeholder(&mut self, node_id: RawNodeId) -> bool {
        let Some(node) = self.tree.nodes.get(node_id) else {
            return false;
        };
        if node.tag() != Some("img") {
            return false;
        }
        let Some(taffy_id) = node.taffy_id else {
            return false;
        };
        let Some(crate::node::NodeContext::Image(image)) =
            self.tree.taffy.get_node_context(taffy_id)
        else {
            return false;
        };
        let (have, has_natural) = (image.alt.clone(), image.natural.is_some());
        let want = crate::img_placeholder::wanted_alt(
            &self.tree,
            node,
            have.as_ref(),
            &mut self.font_cx,
            &mut self.layout_cx,
        );
        let stale = has_natural
            && node
                .attributes()
                .get("src")
                .is_none_or(|s| self.tree.image_cache.get(s).is_none());
        // Whether its Taffy style should drop its size (an alt placeholder
        // too small for its box), against whether it does: a failure or a
        // picture arriving changes that without a restyle.
        let ignore = crate::img_placeholder::ignores_size(&self.tree, node);
        let ignored = node.img_size_ignored;
        // And whether a grid should keep it at its own size: a failed
        // picture is an ordinary box there, which stretches (#2700).
        let aligns = crate::replaced::normal_aligns_as_start(&self.tree, node);
        let aligned = self
            .tree
            .taffy
            .style(taffy_id)
            .is_ok_and(|s| s.normal_aligns_as_start);
        if ignore != ignored || aligns != aligned {
            self.tree.nodes[node_id].img_size_ignored = ignore;
            self.rewrite_taffy_style(node_id);
        }
        if want == have && !stale && ignore == ignored {
            return false;
        }
        let Some(crate::node::NodeContext::Image(image)) =
            self.tree.taffy.get_node_context_mut(taffy_id)
        else {
            return false;
        };
        image.alt = want;
        if stale {
            image.natural = None;
        }
        let _ = self.tree.taffy.mark_dirty(taffy_id);
        self.tree.invalidation.layout_dirty = true;
        // A default `<img>` is an atomic inline, measured detached from the
        // root tree, as `drain_pending_images` explains.
        self.tree
            .seed_ifc(node_id, crate::ifc_scope::IfcSeed::Subtree);
        self.mark_atomic_inline_dirty(node_id);
        self.push_dirty_flags(node_id, DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        true
    }

    /// Request an image load for a node's `src` attribute.
    ///
    /// If the image is already decoded in the cache, updates intrinsic dimensions
    /// immediately. Otherwise kicks off an async load on a background thread.
    pub(crate) fn request_image_load_for_node(&mut self, node_id: RawNodeId, src: &str) {
        if src.is_empty() {
            // `src=""` names nothing to load, and the browser fires `error`
            // for it (a missing `src` fires nothing, and never reaches here).
            self.tree.queue_img_error(node_id);
            return;
        }

        // Data URIs are decoded synchronously and inserted directly into the
        // image cache (not the pending queue). This ensures that when a signal
        // triggers a re-render and creates a new img element, the cache lookup
        // in the "already in cache" path below finds the Decoded entry immediately.
        if src.starts_with("data:") {
            if !self.tree.image_cache.contains(src) {
                self.decode_data_url_in_place(src);
            }
            // Fall through to the "already in cache" path to set NodeContext
            // dimensions on this node (works for both first render and re-renders).
        } else if !self.tree.image_cache.contains(src)
            && let Some(loader) = self.tree.image_loader.clone()
            && rinch_core::image::is_rgba_source(src)
        {
            // Recorded before the registry is read, so that a reload from
            // another thread after the read reaches this document (review of
            // #2860; `resolve_registered`).
            self.tree.image_cache.mark_loading(src.to_string());
            match crate::image_cache::resolve_registered(src) {
                // A `register_rgba` picture is decoded and in memory
                // already: it is in the cache now, in the frame that names
                // it (#2857). A failure (no such name) falls to "already
                // known" below, and the next drain gives the `<img>` its
                // placeholder.
                Some(answer) => self.tree.image_cache.take_resolved(src, answer),
                // An app's loader answers the scheme: as any source.
                None => {
                    if !self.tree.image_cache.take_shared(src, &loader) {
                        self.start_img_load(node_id, src, loader);
                        return;
                    }
                }
            }
        } else if !self.tree.image_cache.contains(src)
            && let Some(loader) = self.tree.image_loader.clone()
            && !self.tree.image_cache.take_shared(src, &loader)
        {
            // No document shows it: `take_shared` marked it loading (before
            // it asked the store, so a reload from another thread reaches
            // this document, review of #2760); start its load. When one
            // does, it is in the cache now and the path below sizes the node.
            self.start_img_load(node_id, src, loader);
            return;
        }

        // Check if already in cache
        if let Some(img) = self.tree.image_cache.get(src) {
            // Already decoded — update intrinsic dimensions on the Taffy node
            let natural = img.natural();
            let aspect = self.tree.nodes[node_id].computed_style.aspect_ratio;
            if let Some(taffy_id) = self.tree.nodes[node_id].taffy_id {
                let _ = self.tree.taffy.set_node_context(
                    taffy_id,
                    Some(crate::node::NodeContext::Image(Box::new(
                        crate::node::ImageMeasure {
                            src: src.to_string(),
                            natural: Some(natural),
                            aspect,
                            ..crate::node::ImageMeasure::new(node_id)
                        },
                    ))),
                );
                let _ = self.tree.taffy.mark_dirty(taffy_id);
            }
            // A default `<img>` is an atomic inline, measured detached from
            // the root tree (`drain_pending_images`): without this a picture
            // written over an inline alt placeholder (#2309) kept the
            // placeholder's box, and at an unchanged viewport no layout ran.
            self.tree.invalidation.layout_dirty = true;
            self.tree
                .seed_ifc(node_id, crate::ifc_scope::IfcSeed::Subtree);
            self.mark_atomic_inline_dirty(node_id);
            self.push_dirty_flags(node_id, DirtyFlags::LAYOUT | DirtyFlags::PAINT);
            return;
        }

        // If already loading, don't re-request
        if self.tree.image_cache.contains(src) {
            // A picture already known to have failed — another element's
            // earlier load, or a malformed `data:` URL just decoded in place —
            // fails for this element too: the browser fires `error` at every
            // `<img>` naming it (#2202/#2203). A failure listed among the
            // newly failed is queued again by the drain; the queue keeps one.
            if self.tree.image_cache.is_failed(src) {
                self.tree.queue_img_error(node_id);
            }
            return;
        }

        // Mark as loading and kick off background load
        let Some(loader) = self.tree.image_loader.clone() else {
            return;
        };

        self.tree.image_cache.mark_loading(src.to_string());
        self.start_img_load(node_id, src, loader);
    }

    /// Give an `<img>` whose `src` was just marked loading its 0x0 context
    /// and start the load.
    fn start_img_load(
        &mut self,
        node_id: RawNodeId,
        src: &str,
        loader: std::sync::Arc<dyn rinch_core::image::ImageLoader>,
    ) {
        // Update NodeContext with src (0x0 dims while loading)
        let aspect = self.tree.nodes[node_id].computed_style.aspect_ratio;
        if let Some(taffy_id) = self.tree.nodes[node_id].taffy_id {
            let _ = self.tree.taffy.set_node_context(
                taffy_id,
                Some(crate::node::NodeContext::Image(Box::new(
                    crate::node::ImageMeasure {
                        src: src.to_string(),
                        natural: None,
                        aspect,
                        ..crate::node::ImageMeasure::new(node_id)
                    },
                ))),
            );
        }

        // Kick off async load — result goes to PENDING_IMAGES static queue,
        // tagged with this document's identity (#137)
        crate::image_cache::request_image_load(self.doc_key, src.to_string(), loader);
    }

    /// Load `src` again in this document: what
    /// [`reload_image`](crate::image_cache::reload_image) does to each live
    /// document at its next layout, available directly to a host that holds
    /// the document. See [`ImageCache::begin_reload`](crate::image_cache::ImageCache::begin_reload)
    /// for what happens to a failed, decoded, loading or unknown source.
    /// Nothing happens while the document has no loader.
    ///
    /// Decoded pictures are shared between documents (#2757): this forgets
    /// the shared one, so this document's load is a fresh one. Other documents
    /// keep showing what they hold until they are reloaded themselves
    /// ([`reload_image`](crate::image_cache::reload_image) reaches them all).
    pub fn reload_image(&mut self, src: &str) {
        if self.tree.image_loader.is_none() {
            return;
        }
        crate::image_cache::forget_shared(src);
        self.reload_image_here(src);
    }

    /// [`Self::reload_image`] for a source the process-wide reload already
    /// forgot in the shared store: every document it reaches shares one new
    /// load.
    fn reload_image_here(&mut self, src: &str) {
        let Some(loader) = self.tree.image_loader.clone() else {
            return;
        };
        if self.tree.image_cache.begin_reload(src) {
            crate::image_cache::request_image_load(self.doc_key, src.to_string(), loader);
        }
    }

    /// Decode a `data:` URL's picture into the cache now, on this thread: no
    /// loader is offered one, and none is needed (#2100). A malformed one is
    /// recorded as failed, so it is not decoded again per element.
    fn decode_data_url_in_place(&mut self, src: &str) {
        match crate::image_cache::decode_data_url_image(src) {
            Ok(img) => self
                .tree
                .image_cache
                .insert_reloadable(src.to_string(), std::sync::Arc::new(img)),
            Err(e) => {
                tracing::warn!("Failed to decode data URI image: {}", e);
                self.tree.image_cache.mark_failed(src.to_string(), e);
            }
        }
    }

    /// Start the loads of the background-image URLs the cascade produced
    /// since the last call.
    ///
    /// A `data:` URL is decoded here, in place, as an `<img>`'s is: it is in
    /// the cache before this frame paints, and needs no loader (#2100; it
    /// used to go to the document's loader, which read it as a file name).
    pub fn request_background_image_loads(&mut self) {
        // Only URLs a cascade produced since the last call (see
        // `PendingImages::pending_background_urls`), never a walk of the slab.
        if self.tree.images.pending_background_urls.is_empty() {
            return;
        }
        let loader = self.tree.image_loader.clone();
        let mut kept = Vec::new();
        for url in std::mem::take(&mut self.tree.images.pending_background_urls) {
            // A URL two nodes share, or one that finished loading since it
            // was noted, is started once.
            if self.tree.image_cache.contains(&url) {
                continue;
            }
            if url.starts_with("data:") {
                self.decode_data_url_in_place(&url);
                continue;
            }
            // Kept for the first layout with a loader installed.
            let Some(loader) = loader.clone() else {
                kept.push(url);
                continue;
            };
            // A `register_rgba` picture is taken in now, in this frame
            // (#2857): it is decoded and in memory already. Recorded before
            // the registry is read, so that a reload from another thread
            // after the read reaches this document (review of #2860).
            if rinch_core::image::is_rgba_source(&url) {
                self.tree.image_cache.mark_loading(url.clone());
                if let Some(answer) = crate::image_cache::resolve_registered(&url) {
                    self.tree.image_cache.take_resolved(&url, answer);
                    continue;
                }
            }
            // Another document shows this picture: take it, no load
            // (#2757). Otherwise `take_shared` marked it loading.
            if self.tree.image_cache.take_shared(&url, &loader) {
                continue;
            }
            crate::image_cache::request_image_load(self.doc_key, url, loader);
        }
        self.tree.images.pending_background_urls = kept;
    }

    /// The `<img>` elements whose picture failed to load since the last call
    /// (#2202/#2203): what the browser fires `error` at. The facade fires
    /// each one's `onerror` (`data-onerror`) after layout. Each element is
    /// listed once per call, and only while it still names a picture that
    /// failed, or an empty `src` (which the browser fails too): one whose `src`
    /// was rewritten to a good picture since is left out.
    pub fn drain_img_errors(&mut self) -> Vec<rinch_core::dom::NodeId> {
        let queued = std::mem::take(&mut self.tree.images.pending_img_errors);
        queued
            .into_iter()
            .filter(|&id| {
                self.tree.nodes.get(id).is_some_and(|n| {
                    n.tag() == Some("img")
                        && n.attributes()
                            .get("src")
                            .is_some_and(|s| s.is_empty() || self.tree.image_cache.shows_failure(s))
                })
            })
            .map(rinch_core::dom::NodeId)
            .collect()
    }

    /// Drain completed image loads and update Taffy nodes with intrinsic dimensions.
    ///
    /// Called before layout to pick up newly decoded images.
    ///
    /// Returns true only if a decode changed an `<img>`'s intrinsic size, i.e.
    /// if the tree needs a Taffy recompute. A `background-image` decode changes
    /// no box, so it returns false and is published by marking its users
    /// paint-dirty instead — a full re-layout for a paint-only change would be
    /// wasted work, and leaving those users *out* of `paint_dirty_nodes` would
    /// let the software renderer's dirty-region path repaint some other node's
    /// rect and skip the freshly decoded background entirely.
    pub fn drain_pending_images(&mut self) -> bool {
        // Sources `reload_image` named since the last drain are started first.
        for src in crate::image_cache::take_pending_reloads(self.doc_key) {
            self.reload_image_here(&src);
        }
        let newly_decoded = self.tree.image_cache.drain_pending(self.doc_key);
        // An answer that was in flight when its source was reloaded has been
        // dropped by the drain; ask for the source again.
        let retries = self.tree.image_cache.take_retries();
        if let Some(loader) = self.tree.image_loader.clone() {
            for src in retries {
                crate::image_cache::request_image_load(self.doc_key, src, loader.clone());
            }
        }
        let mut layout_changed = false;
        // A failed load turns each `<img>` naming it into a placeholder
        // (#2309): an inline one changes its box, a sized one only what it
        // draws.
        for src in self.tree.image_cache.take_newly_failed() {
            // A `register_rgba` picture taken away: the backgrounds that drew
            // it now draw nothing, so they repaint too. (Any other failure
            // had no picture before, so its backgrounds drew nothing already.)
            if rinch_core::image::is_unregistered_rgba(&src) {
                let bg_ids: Vec<RawNodeId> = self
                    .tree
                    .nodes
                    .iter()
                    .filter_map(|(id, node)| {
                        node.computed_style
                            .paint_image_urls()
                            .any(|url| *url == src)
                            .then_some(id)
                    })
                    .collect();
                for node_id in bg_ids {
                    self.push_dirty_flags(node_id, DirtyFlags::PAINT);
                }
            }
            let node_ids: Vec<RawNodeId> = self
                .tree
                .nodes
                .iter()
                .filter(|(_, node)| {
                    node.tag() == Some("img") && node.attributes().get("src") == Some(src.as_str())
                })
                .map(|(id, _)| id)
                .collect();
            for node_id in node_ids {
                layout_changed |= self.sync_img_placeholder(node_id);
                self.push_dirty_flags(node_id, DirtyFlags::PAINT);
                // Its `error` event (#2202/#2203), fired by the facade after
                // layout (`drain_img_errors`).
                self.tree.queue_img_error(node_id);
            }
        }
        if newly_decoded.is_empty() {
            return layout_changed;
        }
        // For each newly decoded image, find <img> nodes referencing it
        // and update their intrinsic dimensions
        for src in &newly_decoded {
            // `background-image: url(src)` and `mask-image: url(src)` users
            // (#2099): no intrinsic size feeds layout, but their pixels
            // changed, so they must be in the dirty region the next paint
            // clears and redraws.
            let bg_ids: Vec<RawNodeId> = self
                .tree
                .nodes
                .iter()
                .filter_map(|(id, node)| {
                    node.computed_style
                        .paint_image_urls()
                        .any(|url| url == src)
                        .then_some(id)
                })
                .collect();
            for node_id in bg_ids {
                self.push_dirty_flags(node_id, DirtyFlags::PAINT);
            }

            let Some(natural) = self.tree.image_cache.get(src).map(|i| i.natural()) else {
                continue;
            };

            // Scan all nodes for img elements with matching src
            let node_ids: Vec<RawNodeId> = self
                .tree
                .nodes
                .iter()
                .filter_map(|(id, node)| {
                    if node.tag() == Some("img") && node.attributes().get("src") == Some(src) {
                        Some(id)
                    } else {
                        None
                    }
                })
                .collect();

            for node_id in node_ids {
                let aspect = self.tree.nodes[node_id].computed_style.aspect_ratio;
                if let Some(taffy_id) = self.tree.nodes[node_id].taffy_id {
                    let _ = self.tree.taffy.set_node_context(
                        taffy_id,
                        Some(crate::node::NodeContext::Image(Box::new(
                            crate::node::ImageMeasure {
                                src: src.clone(),
                                natural: Some(natural),
                                aspect,
                                ..crate::node::ImageMeasure::new(node_id)
                            },
                        ))),
                    );
                    let _ = self.tree.taffy.mark_dirty(taffy_id);
                }
                self.push_dirty_flags(node_id, DirtyFlags::LAYOUT | DirtyFlags::PAINT);

                // `<img>` is `inline-block` in the UA sheet, so a default-styled
                // one is *detached from the root Taffy tree* and pre-measured by
                // `compute_inline_block_layouts` — which `resolve_layout` runs
                // only under `ifc_dirty`. Re-contexting the detached Taffy node
                // therefore changes nothing on its own: the 0x0 box measured
                // while the image was still loading is what stays, however many
                // frames the wake produces. This is the invalidation that makes
                // the decoded size actually reach the box.
                self.tree
                    .seed_ifc(node_id, crate::ifc_scope::IfcSeed::Subtree);

                layout_changed = true;
            }
        }

        layout_changed
    }
}

impl RinchDocument {
    /// Every element of the document matching the CSS `selector`, in
    /// document order (`document.querySelectorAll`; [`crate::query`]).
    pub fn query_selector_all(&self, selector: &str) -> Vec<rinch_core::dom::NodeId> {
        crate::query::query_all(&self.tree, self.tree.root_id, selector)
            .into_iter()
            .map(rinch_core::dom::NodeId)
            .collect()
    }

    /// Recursively collect text content from a node and its descendants.
    pub(crate) fn collect_text_content(&self, node_id: RawNodeId, result: &mut String) {
        let Some(node) = self.tree.nodes.get(node_id) else {
            return;
        };
        match &node.kind {
            crate::node::NodeKind::Text(data) => result.push_str(&data.content),
            crate::node::NodeKind::Element(_) => {
                for &child_id in &node.children {
                    self.collect_text_content(child_id, result);
                }
            }
            _ => {}
        }
    }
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
