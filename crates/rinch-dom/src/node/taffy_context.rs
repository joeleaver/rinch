//! The context a layout box is measured with ([`NodeContext`]), and the
//! DOM node a Taffy node stands for.
//!
//! **Every box that stands for a DOM node has a context naming that node**:
//! an element's is [`NodeContext::Element`] unless something gives it a
//! measure, a text leaf's [`NodeContext::Text`], and so on.
//!
//! The contexts live in rinch's layout tree ([`super::LayoutTree`]), one per
//! box. Taffy's own context for each of its nodes is the
//! [`super::LayoutBoxId`] it lays out, which is how a Taffy id leads back to
//! its DOM node ([`dom_node_of`]); there is no map from Taffy ids to DOM ids
//! beside it (`NodeTree::taffy_map` was one, 32 bytes a Taffy node,
//! `docs/internals/memory.md`).
//!
//! The enum is kept to 16 bytes, paid in every box's entry: the variants
//! only images, form controls and other replaced elements use are boxed,
//! and a text leaf's text and style are not copied into it but read off the
//! DOM when it is measured ([`TextMeasure::of`]). The size is pinned by a
//! test below.

use peniko::color::{AlphaColor, Srgb};

use super::{Node, NodeKind, RawNodeId};
use crate::node_slab::NodeSlab;

/// Context stored in Taffy nodes for measurement, naming the DOM node the
/// Taffy node stands for (see the module docs).
#[derive(Debug, Clone, PartialEq)]
pub enum NodeContext {
    /// A text leaf (the text node's id): Taffy lays the text out, measured by
    /// Parley out of the text node and its parent's style
    /// ([`TextMeasure::of`]).
    Text(RawNodeId),
    /// An element with no measure of its own (its id).
    Element(RawNodeId),
    /// An image element, with its intrinsic dimensions (0x0 while loading).
    Image(Box<ImageMeasure>),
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
    /// measure closure (`layout_engine/taffy_compute.rs`), so a non-leaf virtualized root
    /// would silently report 0 instead of its estimate.
    ///
    /// `setup_inline_formatting_contexts` enforces this: it sweeps the stale
    /// context off any node not (re)marked a root this pass (a leaf's too,
    /// #896: Taffy would measure it as an empty IFC), and a
    /// `debug_assertions` validator
    /// ([`crate::RinchDocument::ifc_leaf_invariant_violations`]) checks the
    /// invariant after every setup pass.
    /// Stores the IFC root's id. On the root's own Taffy node that is the
    /// node it stands for; a dedicated measure leaf names its root too but
    /// stands for no DOM node, which [`dom_node_of`] tells apart by the id
    /// it is named by ([`super::LayoutBoxId::measure_leaf`]).
    InlineRoot(RawNodeId),
    /// A text-entry form control — `<textarea>`, or an `<input>` of a
    /// text-like type — whose value is an attribute rather than a child, so
    /// nothing in the tree gives it a content size (#297). See
    /// [`FormControlMeasure`].
    FormControl(Box<FormControlMeasure>),
    /// A `<canvas>`, `<video>` or `<iframe>` (#1173): a replaced element with
    /// no content of its own. See [`ReplacedMeasure`].
    Replaced(Box<ReplacedMeasure>),
}

impl NodeContext {
    /// The DOM node this context names: the node itself, or for
    /// [`Self::InlineRoot`] the IFC root, which a measure leaf names without
    /// standing for it ([`dom_node_of`] checks).
    pub fn named_node(&self) -> RawNodeId {
        match self {
            Self::Text(id) | Self::Element(id) | Self::InlineRoot(id) => *id,
            Self::Image(m) => m.node,
            Self::FormControl(m) => m.node,
            Self::Replaced(m) => m.node,
        }
    }
}

/// The DOM node Taffy node `taffy_id` stands for: the node whose own box it
/// lays out ([`super::LayoutBoxId::dom_node`]). `None` for an IFC measure
/// leaf (`LayoutBoxId::measure_leaf`), a removed box, and one whose node was
/// freed.
pub fn dom_node_of(
    taffy: &super::LayoutTree,
    nodes: &NodeSlab,
    taffy_id: taffy::NodeId,
) -> Option<RawNodeId> {
    let id = taffy.box_of(taffy_id)?.dom_node()?;
    nodes.contains(id).then_some(id)
}

/// [`NodeContext::Image`]'s payload.
#[derive(Debug, Clone, PartialEq)]
pub struct ImageMeasure {
    /// The `<img>` element.
    pub node: RawNodeId,
    pub src: String,
    /// The decoded image's natural size and ratio
    /// ([`crate::image_cache::DecodedImage::natural`]); `None` while
    /// loading or after a failure. An SVG file may lack a dimension or
    /// both (#2111).
    pub natural: Option<crate::svg_image::NaturalSize>,
    /// The element's computed `aspect-ratio` (#1286), which carries the
    /// ratio its `width` and `height` attributes map to (#684,
    /// `aspect-ratio: auto w / h`, [`crate::replaced::attribute_ratio`])
    /// unless an author rule replaced it: it sizes the image while it has
    /// no natural size, and a `<ratio>` without `auto` replaces a loaded
    /// image's own ratio. Kept current by
    /// `crate::replaced::sync_replaced_measure`.
    pub aspect: crate::computed_style::AspectRatioValue,
    /// The `alt` text an image with no picture shows in its place (#2309,
    /// [`crate::img_placeholder`]), shaped: `Some` while it is a
    /// placeholder with alt text. An inline one is measured from it
    /// (`crate::replaced::measure_image`); paint draws it re-broken.
    /// Kept current by `crate::RinchDocument::sync_img_placeholder`.
    pub alt: Option<crate::img_placeholder::AltText>,
}

impl ImageMeasure {
    /// An image with nothing loaded yet.
    pub fn new(node: RawNodeId) -> Self {
        Self {
            node,
            src: String::new(),
            natural: None,
            aspect: Default::default(),
            alt: None,
        }
    }
}

/// [`NodeContext::FormControl`]'s payload. The measure answers
/// `content_width` (its `size` or `cols` in average characters, #1177) and
/// `content_height` (its rows times its line height); Taffy adds the padding
/// and border. Written and kept current by
/// `crate::form_control::sync_form_control_measure`.
#[derive(Debug, Clone, PartialEq)]
pub struct FormControlMeasure {
    /// The control.
    pub node: RawNodeId,
    /// Content-box width: `size` / `cols` times the primary font's average
    /// character width (`crate::form_control::form_control_content_width`).
    pub content_width: f32,
    /// Content-box height: `rows × line-height` (one row for an `<input>`).
    /// Under `field-sizing: content`, one line, and unread: the measure
    /// shapes the text at the width it is given instead.
    pub content_height: f32,
    /// `Some` for a `<textarea>` under `field-sizing: content` (#3203): it is
    /// sized by its text, at the width it is measured at
    /// (`crate::form_control::measure`), not by `rows`/`cols`.
    pub content_sizing: Option<ContentSizing>,
}

/// What a `field-sizing: content` `<textarea>` is measured from (#3203),
/// written by `crate::form_control::sync_form_control_measure` and compared
/// there, so a change of its text or of anything its text is shaped with
/// owes a layout.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContentSizing {
    /// A hash of the text it is sized by (its value, or its placeholder
    /// while empty), the font generation and every style input of the text
    /// builder.
    pub key: u64,
    /// The text's min-content width in px: its widest unbreakable run.
    pub min_width: f32,
    /// The text's max-content width in px: its widest line unwrapped (1, the
    /// caret's, when there is no text).
    pub max_width: f32,
    /// The floor in lines its content height is clamped to (#3264,
    /// `crate::form_control::line_bounds`), in `key` too.
    pub min_lines: Option<u32>,
    /// The cap in lines its content height is clamped to (#3264).
    pub max_lines: Option<u32>,
}

/// [`NodeContext::Replaced`]'s payload: sized from the element's natural
/// dimensions — `width`/`height` attributes on a canvas, the 300x150 default
/// object size otherwise. The measure is `crate::replaced::measure`; written
/// and kept current by `crate::replaced::sync_replaced_measure`.
#[derive(Debug, Clone, PartialEq)]
pub struct ReplacedMeasure {
    /// The element.
    pub node: RawNodeId,
    /// Natural content-box width.
    pub width: f32,
    /// Natural content-box height.
    pub height: f32,
    /// The natural aspect ratio (width / height): a canvas's when both
    /// dimensions are non-zero; a video and an iframe have none.
    pub ratio: Option<f32>,
    /// The element's computed `aspect-ratio` (#1286; a video's carries
    /// the ratio its `width` and `height` attributes map to, #684).
    pub aspect: crate::computed_style::AspectRatioValue,
}

/// What a text leaf is measured with: its text and its parent's inherited
/// text properties, read off the DOM when it is measured or painted.
///
/// It was a copy held in the leaf's context (144 bytes, with two strings, in
/// every context's bucket), refreshed from the parent's style by sync passes
/// that had to run before each measure: a measure before the sync used the
/// copy's placeholders (#625), and a restyle the sync missed measured with
/// the old style (#678). Read here, it is always the style the node has.
///
/// The fields are the `TextMeasure` half of the "one list" documented at
/// [`crate::computed_style::ComputedStyle::same_text_layout_inputs`]: a
/// property read here must be listed there too, or a restyle that changes it
/// keeps the layout it invalidated.
#[derive(Debug, Clone, Copy)]
pub struct TextMeasure<'a> {
    /// The text content to measure.
    pub content: &'a str,
    /// The text node.
    pub node_id: RawNodeId,
    /// Font size in pixels.
    pub font_size: f32,
    /// Font weight (default 400).
    pub font_weight: f32,
    /// Font family CSS value; `sans-serif` when the parent names none.
    pub font_family: &'a str,
    /// The parent's `line-height`.
    pub line_height: crate::computed_style::LineHeightValue,
    /// Text color.
    pub color: AlphaColor<Srgb>,
    /// Whether text wrapping is disabled (white-space: nowrap/pre).
    pub no_wrap: bool,
    /// The parent's `white-space`: how the text's white space is collapsed,
    /// and whether its spaces hang (#1279, #1672).
    pub white_space: crate::computed_style::WhiteSpaceValue,
    /// Extra advance after every typographic character unit, in CSS pixels
    /// (0 is `normal`).
    pub letter_spacing: f32,
    /// Extra advance after every space and no-break space, in CSS pixels
    /// (0 is `normal`).
    pub word_spacing: f32,
    /// The parent's OpenType features and variations (#3305).
    pub font_settings: &'a crate::computed_style::FontSettings,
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

impl<'a> TextMeasure<'a> {
    /// Text node `id`'s measure, or `None` when `id` is not a live text node.
    /// A text node with no parent element takes the document defaults.
    pub fn of(nodes: &'a NodeSlab, id: RawNodeId) -> Option<Self> {
        let node = nodes.get(id)?;
        let NodeKind::Text(text) = &node.kind else {
            return None;
        };
        let parent = node.parent.and_then(|p| nodes.get_live(p));
        Some(Self::with_parent(&text.content, id, parent))
    }

    fn with_parent(content: &'a str, node_id: RawNodeId, parent: Option<&'a Node>) -> Self {
        use crate::computed_style::{
            LineBreakValue, LineHeightValue, OverflowValue, OverflowWrapValue, TextIndentValue,
            TextOverflowValue, WhiteSpaceValue, WordBreakValue,
        };
        let black = AlphaColor::<Srgb>::from_rgba8(0, 0, 0, 255);
        let Some(parent) = parent else {
            return Self {
                content,
                node_id,
                font_size: 16.0,
                font_weight: 400.0,
                font_family: "sans-serif",
                line_height: LineHeightValue::Normal,
                color: black,
                no_wrap: false,
                white_space: WhiteSpaceValue::Normal,
                letter_spacing: 0.0,
                word_spacing: 0.0,
                font_settings: &crate::computed_style::FontSettings::NORMAL,
                overflow_wrap: OverflowWrapValue::default(),
                word_break: WordBreakValue::default(),
                line_break: LineBreakValue::default(),
                hyphens_none: false,
                base_direction: parley::BaseDirection::Ltr,
                text_indent: TextIndentValue::default(),
                text_overflow: TextOverflowValue::default(),
                parent_overflow_hidden: false,
            };
        };
        let cs = &parent.computed_style;
        Self {
            content,
            node_id,
            font_size: cs.font_size,
            font_weight: cs.font_weight,
            font_family: if cs.font_family.is_empty() {
                "sans-serif"
            } else {
                &cs.font_family
            },
            line_height: cs.line_height,
            color: cs.color.unwrap_or(black),
            no_wrap: matches!(
                cs.white_space,
                WhiteSpaceValue::NoWrap | WhiteSpaceValue::Pre
            ),
            white_space: cs.white_space,
            letter_spacing: cs.letter_spacing,
            word_spacing: cs.word_spacing,
            font_settings: &cs.font_settings,
            overflow_wrap: cs.overflow_wrap,
            word_break: cs.word_break,
            line_break: cs.line_break,
            hyphens_none: cs.hyphens_none,
            base_direction: cs.base_direction(),
            text_indent: cs.text_indent,
            text_overflow: cs.text_overflow,
            parent_overflow_hidden: matches!(
                cs.overflow_x,
                OverflowValue::Hidden | OverflowValue::Clip
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every layout box's entry holds one context, so this size is paid
    /// per box. It was 144 bytes while a text leaf's context held a
    /// copy of its text and style; a variant that grows it past 16 bytes
    /// belongs behind a box like the image's.
    #[test]
    fn node_context_is_16_bytes() {
        assert_eq!(std::mem::size_of::<NodeContext>(), 16);
    }
}
