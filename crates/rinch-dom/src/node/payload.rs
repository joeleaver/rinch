//! What a node holds besides its tree links: its Stylo data ([`StyloData`]),
//! its dirty bits ([`DirtyFlags`]), its kind and the element or text payload
//! ([`NodeKind`], [`ElementData`], [`TextData`]), the context Taffy measures
//! it with ([`NodeContext`], [`TextMeasure`]) and its layout ([`LayoutResult`]).

use std::sync::atomic::AtomicBool;

use bitflags::bitflags;
use peniko::color::{AlphaColor, Srgb};

use super::{RawNodeId, invalidate_sibling_marks};

/// A node's Stylo `ElementData`, present or absent.
///
/// Stylo 0.22's `TElement::borrow_data`/`mutate_data`/`ensure_data` return
/// `ElementDataRef`/`ElementDataMut`, which only an `ElementDataWrapper` can
/// hand out (it replaced the `AtomicRefCell<ElementData>` of 0.11; its borrow
/// checks run in debug builds only). The wrapper is kept for the node's whole
/// life and `present` says whether it holds data, so "no data" reads as `None`
/// exactly as the `Option<ElementData>` this replaces did; clearing resets the
/// data to its default, dropping the styles it held.
#[derive(Default)]
pub struct StyloData {
    data: style::data::ElementDataWrapper,
    present: AtomicBool,
}

impl StyloData {
    /// Whether the node has element data (it may still hold no primary style).
    #[inline]
    pub fn has_data(&self) -> bool {
        self.present.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// The node's element data, if it has any.
    #[inline]
    pub fn borrow(&self) -> Option<style::data::ElementDataRef<'_>> {
        self.has_data().then(|| self.data.borrow())
    }

    /// The node's element data, mutably, if it has any.
    #[inline]
    pub fn borrow_mut(&self) -> Option<style::data::ElementDataMut<'_>> {
        self.has_data().then(|| self.data.borrow_mut())
    }

    /// The node's element data, created (default) if it had none.
    #[inline]
    pub fn ensure(&self) -> style::data::ElementDataMut<'_> {
        let mut data = self.data.borrow_mut();
        if !self.has_data() {
            invalidate_sibling_marks();
            *data = style::data::ElementData::default();
            self.present
                .store(true, std::sync::atomic::Ordering::Relaxed);
        }
        data
    }

    /// Replace the node's element data.
    pub fn set(&self, value: style::data::ElementData) {
        invalidate_sibling_marks();
        *self.data.borrow_mut() = value;
        self.present
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// Drop the node's element data (the next style pass recascades it).
    pub fn clear(&self) {
        if self.has_data() {
            invalidate_sibling_marks();
            *self.data.borrow_mut() = style::data::ElementData::default();
            self.present
                .store(false, std::sync::atomic::Ordering::Relaxed);
        }
    }
}

bitflags! {
    /// Tracks what needs updating for a node.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct DirtyFlags: u8 {
        /// Needs style recomputation.
        const STYLE    = 0b0001;
        /// Needs layout.
        const LAYOUT   = 0b0010;
        /// Needs repaint.
        const PAINT    = 0b0100;
        /// Children changed (structural mutation).
        const CHILDREN = 0b1000;
    }
}

/// The type of a DOM node.
#[derive(Debug, Clone)]
pub enum NodeKind {
    /// Document root.
    Document,
    /// An HTML element (div, span, p, etc).
    Element(ElementData),
    /// A text node.
    Text(TextData),
    /// A comment node (used as marker/placeholder).
    Comment(String),
}

/// Data specific to element nodes.
#[derive(Debug, Clone)]
pub struct ElementData {
    /// Tag name (e.g., "div", "span", "button").
    pub tag: String,
}

/// Data specific to text nodes.
#[derive(Debug, Clone)]
pub struct TextData {
    /// Text content.
    pub content: String,
}

/// Context stored in Taffy nodes for measurement.
#[derive(Debug, Clone)]
pub enum NodeContext {
    /// Text content that needs Parley measurement.
    Text(TextMeasure),
    /// Element (no custom measurement needed).
    Element,
    /// Image element with intrinsic dimensions (0x0 while loading).
    Image {
        src: String,
        /// The decoded image's natural size and ratio
        /// ([`crate::image_cache::DecodedImage::natural`]); `None` while
        /// loading or after a failure. An SVG file may lack a dimension or
        /// both (#2111).
        natural: Option<crate::svg_image::NaturalSize>,
        /// The element's computed `aspect-ratio` (#1286), which carries the
        /// ratio its `width` and `height` attributes map to (#684,
        /// `aspect-ratio: auto w / h`, [`crate::replaced::attribute_ratio`])
        /// unless an author rule replaced it: it sizes the image while it has
        /// no natural size, and a `<ratio>` without `auto` replaces a loaded
        /// image's own ratio. Kept current by
        /// `crate::replaced::sync_replaced_measure`.
        aspect: crate::computed_style::AspectRatioValue,
        /// The `alt` text an image with no picture shows in its place (#2309,
        /// [`crate::img_placeholder`]), shaped: `Some` while it is a
        /// placeholder with alt text. An inline one is measured from it
        /// (`crate::replaced::measure_image`); paint draws it re-broken.
        /// Kept current by `crate::RinchDocument::sync_img_placeholder`.
        alt: Option<crate::img_placeholder::AltText>,
    },
    /// IFC root that needs Parley TreeBuilder measurement.
    ///
    /// **The IFC leaf invariant (#466).** Taffy (0.12 and 0.14 alike) consults a
    /// measure function only on a node with zero children
    /// (`taffy_tree.rs:310-326` in 0.14, the `(_, false)` arm of the
    /// `match (display_mode, has_children)` dispatch). Therefore the Taffy node carrying a live `InlineRoot` must
    /// be childless: the IFC root's own node when inline detachment emptied
    /// it, or its dedicated measure-leaf when out-of-flow children remain
    /// attached. After `setup_inline_formatting_contexts`, no Taffy node with
    /// children carries `InlineRoot`, and every root discovered this pass has
    /// its context on exactly one childless node.
    ///
    /// A non-leaf carrying this context does not merely measure wrong — the
    /// measure is *structurally unreachable* (Taffy runs the block algorithm
    /// instead), so an auto-height IFC root collapses to `h = 0`: the block
    /// algorithm sums in-flow children, of which a root whose inline content
    /// was detached has none. Block virtualization depends on the same
    /// invariant — `estimated_height`'s early return lives *inside* the
    /// measure closure (`layout_engine.rs`), so a non-leaf virtualized root
    /// would silently report 0 instead of its estimate.
    ///
    /// `setup_inline_formatting_contexts` enforces this: it sweeps the stale
    /// context off any node not (re)marked a root this pass (a leaf's too,
    /// #896: Taffy would measure it as an empty IFC), and a
    /// `debug_assertions` validator
    /// ([`crate::RinchDocument::ifc_leaf_invariant_violations`]) checks the
    /// invariant after every setup pass.
    InlineRoot(RawNodeId), // stores the RawNodeId of the IFC root
    /// A text-entry form control — `<textarea>`, or an `<input>` of a
    /// text-like type — whose value is an attribute rather than a child, so
    /// nothing in the tree gives it a content size (#297). The measure
    /// answers `content_width` (its `size` or `cols` in average characters,
    /// #1177) and `content_height` (its rows times its line height); Taffy
    /// adds the padding and border. Written and kept current by
    /// `crate::form_control::sync_form_control_measure`.
    FormControl {
        /// Content-box width: `size` / `cols` times the primary font's average
        /// character width (`crate::form_control::form_control_content_width`).
        content_width: f32,
        /// Content-box height: `rows × line-height` (one row for an `<input>`).
        content_height: f32,
    },
    /// A `<canvas>`, `<video>` or `<iframe>` (#1173): a replaced element with
    /// no content of its own, sized from its natural dimensions —
    /// `width`/`height` attributes on a canvas, the 300x150 default object
    /// size otherwise. The measure is `crate::replaced::measure`; written
    /// and kept current by `crate::replaced::sync_replaced_measure`.
    Replaced {
        /// Natural content-box width.
        width: f32,
        /// Natural content-box height.
        height: f32,
        /// The natural aspect ratio (width / height): a canvas's when both
        /// dimensions are non-zero; a video and an iframe have none.
        ratio: Option<f32>,
        /// The element's computed `aspect-ratio` (#1286; a video's carries
        /// the ratio its `width` and `height` attributes map to, #684).
        aspect: crate::computed_style::AspectRatioValue,
    },
}

/// Text measurement context for Parley.
///
/// All text-relevant CSS properties are stored here so that both the Taffy
/// measure callback and the paint code use identical parameters, preventing
/// layout/paint mismatches.
#[derive(Debug, Clone)]
pub struct TextMeasure {
    /// The text content to measure.
    pub content: String,
    /// Font size in pixels (inherited from parent).
    pub font_size: f32,
    /// Font weight (inherited from parent, default 400).
    pub font_weight: f32,
    /// Font family CSS value (inherited from parent).
    pub font_family: String,
    /// Raw CSS line-height value (e.g. "1.6", "24px", "normal").
    /// Empty means use font metrics default.
    pub line_height_css: String,
    /// DOM node ID for caching the layout after measurement.
    pub node_id: RawNodeId,
    /// Text color (inherited from parent).
    pub color: AlphaColor<Srgb>,
    /// Whether text wrapping is disabled (white-space: nowrap/pre).
    pub no_wrap: bool,
    /// The parent's `white-space`: how the text's white space is collapsed,
    /// and whether its spaces hang (#1279, #1672).
    pub white_space: crate::computed_style::WhiteSpaceValue,
    /// Extra advance after every typographic character unit, in CSS pixels
    /// (inherited from parent; 0 is `normal`).
    pub letter_spacing: f32,
    /// Extra advance after every space and no-break space, in CSS pixels
    /// (inherited from parent; 0 is `normal`).
    pub word_spacing: f32,
    /// Overflow wrap mode (controls emergency line-breaking).
    pub overflow_wrap: crate::computed_style::OverflowWrapValue,
    /// The parent's `word-break` (#2388).
    pub word_break: crate::computed_style::WordBreakValue,
    /// The parent's `line-break` (#2388).
    pub line_break: crate::computed_style::LineBreakValue,
    /// The parent's `hyphens: none` (#2621).
    pub hyphens_none: bool,
    /// The base direction the leaf is laid out in: the parent's
    /// ([`crate::computed_style::ComputedStyle::base_direction`], #2940).
    pub base_direction: parley::BaseDirection,
    /// The parent's `text-indent` (#2628): the text is a flex or grid
    /// container's own, an anonymous item whose first line it indents.
    pub text_indent: crate::computed_style::TextIndentValue,
    /// Text overflow mode (clip or ellipsis).
    pub text_overflow: crate::computed_style::TextOverflowValue,
    /// Whether parent has overflow: hidden (needed for text-overflow to apply).
    pub parent_overflow_hidden: bool,
}

/// Layout result for a node after Taffy computation.
///
/// `x`/`y` are the node's border-box origin relative to its **parent's border
/// box** (Taffy's `Layout.location`: an inset is resolved against the
/// containing block's padding box and the parent's border is added back), so
/// an absolutely-positioned child with `left: 0` inside a parent with a `5px`
/// left border has `x == 5`. The one exception is `position: fixed`, which
/// `read_layout_results` rewrites to be **viewport**-relative
/// (`out_of_flow::place_fixed`): its margin edge at its inset, as CSS puts
/// it, and `auto` margins sharing what two insets leave (#1980, #2002).
/// A fixed box whose containing block is a transformed (or paint-contained)
/// ancestor is no exception: it is placed parent-relative, as an absolute box
/// resolved against that ancestor (#1372, [`Node::box_position`](super::Node::box_position)).
/// Every consumer — paint, hit testing,
/// `compute_absolute_position` — accumulates this field up the parent chain,
/// so only Taffy (or that fixed override) may write it (#236).
///
/// An absolutely positioned box with no positioned ancestor is corrected too
/// (#204), but *without* leaving this space: `read_layout_results` writes the
/// parent-relative **delta** that lands it on the initial containing block, so
/// the field stays parent-relative and every consumer above keeps working
/// unchanged. See `crate::out_of_flow`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LayoutResult {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}
