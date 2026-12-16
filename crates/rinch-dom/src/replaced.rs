//! The natural size of a `<canvas>`, `<video>` and `<iframe>` (#1173).
//!
//! HTML gives a canvas natural dimensions from its `width` and `height`
//! attributes — 300 and 150 when absent or not a valid non-negative integer,
//! each on its own — and so a natural aspect ratio when neither is zero. A
//! `<video>` with no video data and no poster, and an `<iframe>`, have no
//! natural dimensions, so CSS sizes them with the **default object size**,
//! 300x150, and they have no aspect ratio. Measured in Chrome 153: a bare
//! `display: block` canvas or video is 300x150 in a 400px container, an
//! iframe 304x154 (its UA `border: 2px inset`); `width: 100px` gives a canvas
//! 100x50 and a video 100x150.
//!
//! rinch answers it through a Taffy **measure** ([`NodeContext::Replaced`]),
//! as it does an `<input>`'s line ([`crate::form_control`]), and marks the
//! element's Taffy style `item_is_replaced`, so a block container does not
//! stretch it to its own width (CSS 2.1 §10.3.4: a block-level replaced
//! element's `auto` width is its inline width). A flex container still
//! stretches it, as in Chrome. A **grid** container does not: its `normal`
//! alignment is `start` for it in both axes, as in Chrome (Taffy's
//! `normal_aligns_as_start`, which rinch sets for [`measures_aspect_ratio`]'s
//! elements and not for a text control; #1280, #2700).
//!
//! A browser renders none of the three elements' children: a canvas's are
//! fallback content, a video's are `<source>`/`<track>` and fallback, an
//! iframe's are ignored. rinch matches that: every **element** child of one
//! is `display: none !important` by the UA sheet (#1288), and the element is
//! always an inline formatting root that the IFC pass leaves **hollow**, as it
//! does a `<textarea>` (#1159), so its children are detached from Taffy, it
//! keeps this context and no fallback text is shaped or painted. Its own
//! inner `display` is ignored ([`ignores_inner_display`]), so `display: flex`
//! lays it out as `block`.
//!
//! An **`<img>`** is the fourth replaced element here, for sizing only
//! (#788, #1150): its natural size is the decoded image's and it always has a
//! ratio, so both of its measure arms answer through `measure`, and it is
//! `item_is_replaced` too ([`is_unstretched_replaced`]). A block `<img>` is
//! its natural width, `margin: 0 auto` centres it, and a lone style `width`
//! or `height` (or a `min-*`/`max-*` clamp) gives the other dimension through
//! the ratio. Its context stays `NodeContext::Image`, which the image cache
//! writes; an image not yet loaded has no natural size.
//!
//! An **`<svg>`** is the fifth (#1797, `svg_context`): its natural size is
//! its `width`/`height` attributes when they are absolute lengths, its ratio
//! theirs when both are, else its `viewBox`'s, and with no natural size it is
//! the default object size. Its children are its drawing, not CSS content,
//! so it is hollow ([`ignores_inner_display`]); `paint/svg.rs` draws them.
//! Its attributes are presentation attributes, mapped like the dimension
//! attributes below but read as CSS lengths (`svg_length`).
//!
//! **The `width` and `height` attributes of an `<img>`, `<video>` and
//! `<iframe>` are presentational hints** (#684), not natural dimensions:
//! HTML maps each to the property of its name, read by the rules for parsing
//! dimension values (`rinch_core::dom::parse_html_dimension`: pixels or a
//! percentage), in a declaration block Stylo cascades below every author rule
//! (`dimension_hints_css`, `Node::presentational_hints`). On an `<img>` and
//! a `<video>` the pair also maps to `aspect-ratio: auto w / h`
//! ([`attribute_ratio`]) when both are lengths above zero: the ratio of an
//! image with no natural size (not loaded, or failed) and of a video, so
//! `<img width=100 height=50 style="width: 200px; height: auto">` is 200x100
//! before its image arrives. A loaded image's own ratio replaces it. The
//! ratio is a hint like the sizes (#1286), so an author `aspect-ratio`
//! replaces it: `aspect-ratio: auto; width: 200px; height: auto` on an
//! unloaded hinted image is 200x0, as in Chrome. The hints sit below every
//! author rule and above the UA sheet's normal rules.
//!
//! **`aspect-ratio`** (#1286) reaches the four elements' measure, not
//! Taffy ([`measures_aspect_ratio`]): the measure context carries the
//! computed value and `measure` weighs it against the natural ratio
//! (`AspectRatioValue::used_ratio`) — a `<ratio>` without `auto` replaces
//! it, `auto <ratio>` is used only when there is none (a video, an iframe,
//! an image not loaded). A `<ratio>` without `auto` relates the
//! `box-sizing` box's sizes; a natural ratio and `auto <ratio>`'s (the
//! attributes' hint included) the content box's. An image with no picture
//! keeps its attributes' box and draws a placeholder in it, and one with
//! `alt` text and not both dimensions is an inline-block of its text (`measure_image`,
//! #2309, [`crate::img_placeholder`]).
//!
//! [`is_unstretched_replaced`] also covers a line-sized `<input>` /
//! `<textarea>` (#1195): it is not sized here (its measure stays
//! [`NodeContext::FormControl`], in [`crate::form_control`]), only unstretched
//! — a `display: block` text control keeps its `size`/`cols` width in Chrome
//! instead of filling its container.
//!
//! **Not modelled:** a desktop `<video>` never holds video data (rinch's
//! `VideoViewport` is a `div`), so a poster or a loaded video's natural size
//! never applies. A `<video>` with a mapped ratio and both dimensions `auto`
//! is 300 wide and as tall as the ratio says, where Chrome 153 stretches it
//! to its container's width. The other presentational attributes (`hspace`,
//! `vspace`, `border`, `align` on an image; `<hr width>`; a table's) are
//! mapped in `legacy_hints.rs`.

mod compressed;
mod natural;
mod sizing;

pub(crate) use compressed::{
    compressed_inline_fit, compressed_inline_min_content, contribution, min_content_style,
    sizing_to_fit,
};
pub use natural::SVG_FILL_WIDTH;
pub(crate) use natural::{default_sized, image_natural_size, measure_image, svg_length};
use natural::{replaced, svg_context};
pub(crate) use sizing::{has_natural_width, measure};

use crate::node::{Node, NodeContext, NodeTree};

/// The CSS default object size (css-images-3 §4.3), and a canvas's default
/// bitmap size.
pub const DEFAULT_OBJECT_SIZE: (f32, f32) = (300.0, 150.0);

/// Whether `tag` is sized from a natural or default object size by this
/// module.
pub fn has_default_object_size(tag: &str) -> bool {
    matches!(tag, "canvas" | "video" | "iframe")
}

/// Whether `node` is one of [`has_default_object_size`]'s elements, which
/// render none of their children.
pub fn is_replaced_without_content(node: &Node) -> bool {
    node.tag().is_some_and(has_default_object_size)
}

/// Whether `node`'s `aspect-ratio` is read by `measure` (an `<img>` and
/// [`is_replaced_without_content`]'s three) rather than by Taffy (#1286).
pub fn measures_aspect_ratio(node: &Node) -> bool {
    node.tag()
        .is_some_and(|tag| tag == "img" || tag == "svg" || has_default_object_size(tag))
}

/// Whether `node` renders none of its children and so has no inner display
/// of its own — a text control ([`crate::form_control::is_value_control`]) or
/// one of [`has_default_object_size`]'s elements (#1178, #1288). A browser
/// lays such an element out as a replaced box whatever its `display` says
/// inside: `display: flex` on a canvas is a block-level box, `inline-grid` an
/// inline-level one. rinch maps `flex`/`grid` to block and
/// `inline-flex`/`inline-grid` to inline-block in its
/// [`crate::node::DisplayMode`], so it stays a block container: the IFC pass
/// makes it a hollow root, which detaches its children from Taffy and so
/// reaches its measure. Its Taffy `display` may still say `Flex`; Taffy runs
/// the measure of any childless node whatever its display.
pub fn ignores_inner_display(node: &Node) -> bool {
    crate::form_control::is_value_control(node)
        || is_replaced_without_content(node)
        || matches!(node.tag(), Some("select" | "svg"))
}

/// Whether a grid lays `node` out at its own size where its alignment is
/// `normal` (Taffy's `Style::normal_aligns_as_start`; css-align-3 §6.1,
/// #1280, #2700): one of [`measures_aspect_ratio`]'s elements while it is a
/// replaced box. Not an `<img>` whose load failed, nor one with no `src` and
/// `alt` text: Chrome 157 lays those out as an ordinary box, which a grid
/// stretches (a failed picture in a 300x200 grid is 300x200, with or
/// without `alt`). One still loading, or with neither `src` nor `alt`, is a
/// replaced box with no size yet (0x0 at the start of its area).
pub(crate) fn normal_aligns_as_start(tree: &NodeTree, node: &Node) -> bool {
    if !measures_aspect_ratio(node) {
        return false;
    }
    if node.tag() != Some("img") {
        return true;
    }
    match node.attributes().get("src").map(|s| s.trim_ascii()) {
        Some(src) if !src.is_empty() => !tree.image_cache.shows_failure(src),
        _ => crate::img_placeholder::alt_text(node).is_none(),
    }
}

/// Whether a block container sizes `node` as a replaced element rather than
/// stretching it to its own width (CSS 2.1 §10.3.4): an `<img>` (#788),
/// [`is_replaced_without_content`]'s three, and a line-sized `<input>` /
/// `<textarea>` (#1195) — Chrome treats a text-entry control as "auto width
/// fits content" even at `display: block`.
/// `crate::form_control::is_line_sized_control` answers `true` for
/// those controls: not `checkbox`/`radio`/`range`/`color`/`image`/`hidden`.
/// A range is not line-sized but is unstretched too, through its own clause
/// (#3738): Chrome 159 keeps a `display: block` range at its 129px track. The
/// other five's own intrinsic sizes this crate does not model, and their
/// block-stretch behaviour is out of scope for #1195. Read into Taffy's
/// `item_is_replaced`.
pub fn is_unstretched_replaced(node: &Node) -> bool {
    node.tag()
        .is_some_and(|tag| tag == "img" || tag == "svg" || has_default_object_size(tag))
        || crate::form_control::is_line_sized_control(node)
        || crate::form_control::step::is_range_input(node)
}

/// Whether HTML maps the `width` and `height` attributes of `tag` to the
/// properties of those names (#684), or SVG does (an `<svg>`'s are
/// presentation attributes, #1797). A canvas's are its bitmap's size
/// instead ([`replaced_context`]).
pub fn maps_dimension_attributes(tag: &str) -> bool {
    matches!(tag, "img" | "video" | "iframe" | "svg")
}

fn dimension_attribute(node: &Node, name: &str) -> Option<rinch_core::dom::HtmlDimension> {
    rinch_core::dom::parse_html_dimension(node.attributes().get(name)?)
}

/// The declarations the `width` and `height` attributes of `node` map to, as
/// CSS text, or `None` when neither parses. The caller has checked
/// [`maps_dimension_attributes`].
pub(crate) fn dimension_hints_css(node: &Node) -> Option<String> {
    use rinch_core::dom::HtmlDimension;
    use std::fmt::Write;
    let mut css = String::new();
    if node.tag() == Some("svg") {
        // A presentation attribute: the property's own grammar, a bare
        // number being pixels (#1797).
        for name in ["width", "height"] {
            // A negative length is invalid as a property, which Stylo
            // drops; it is still a natural size of 0 ([`svg_natural_length`]).
            if let Some((v, unit)) = node.attributes().get(name).and_then(svg_length) {
                let unit = if unit.is_empty() { "px" } else { unit.as_str() };
                write!(css, "{name}: {v}{unit};").unwrap();
            }
        }
        return (!css.is_empty()).then_some(css);
    }
    for name in ["width", "height"] {
        match dimension_attribute(node, name) {
            Some(HtmlDimension::Length(v)) => write!(css, "{name}: {v}px;").unwrap(),
            Some(HtmlDimension::Percentage(v)) => write!(css, "{name}: {v}%;").unwrap(),
            None => {}
        }
    }
    // The pair's ratio, `aspect-ratio: auto w / h` (#684), cascaded like the
    // sizes so that an author `aspect-ratio` replaces it (#1286).
    if let (Some(HtmlDimension::Length(w)), Some(HtmlDimension::Length(h))) = (
        dimension_attribute(node, "width"),
        dimension_attribute(node, "height"),
    ) && attribute_ratio(node).is_some()
    {
        write!(css, "aspect-ratio: auto {w} / {h};").unwrap();
    }
    (!css.is_empty()).then_some(css)
}

/// The aspect ratio (width / height) the `width` and `height` attributes of
/// an `<img>` or `<video>` map to: both must parse as lengths, not
/// percentages, and be above zero. `None` for any other element.
pub fn attribute_ratio(node: &Node) -> Option<f32> {
    use rinch_core::dom::HtmlDimension;
    if !matches!(node.tag(), Some("img" | "video")) {
        return None;
    }
    match (
        dimension_attribute(node, "width")?,
        dimension_attribute(node, "height")?,
    ) {
        (HtmlDimension::Length(w), HtmlDimension::Length(h)) if w > 0.0 && h > 0.0 => {
            let r = (w / h) as f32;
            (r.is_finite() && r > 0.0).then_some(r)
        }
        _ => None,
    }
}

/// The measure context `node` is owed, or `None` for any other element.
pub fn replaced_context(node: &Node) -> Option<NodeContext> {
    let tag = node.tag()?;
    if tag == "svg" {
        return Some(svg_context(node));
    }
    if !has_default_object_size(tag) {
        return None;
    }
    let (dw, dh) = DEFAULT_OBJECT_SIZE;
    let aspect = node.computed_style.aspect_ratio;
    if tag != "canvas" {
        // No natural ratio: a video's `width`/`height` attributes reach its
        // computed `aspect-ratio` as a presentational hint (#684, #1286).
        return Some(replaced(node, dw, dh, None, aspect));
    }
    // HTML: a canvas's `width`/`height` content attributes are parsed with
    // the rules for non-negative integers; a missing or invalid one takes
    // its default (300, 150), independently of the other.
    let dim = |name: &str, default: f32| {
        node.attributes()
            .get(name)
            .and_then(rinch_core::dom::parse_html_non_negative_integer)
            .map_or(default, |v| v as f32)
    };
    let (width, height) = (dim("width", dw), dim("height", dh));
    let ratio = (width > 0.0 && height > 0.0).then(|| width / height);
    Some(replaced(node, width, height, ratio, aspect))
}

/// Make the Taffy measure context of `node_id` say what [`replaced_context`]
/// says, and answer whether it had to change (the caller then owes a layout:
/// `set_node_context` has already marked the Taffy node dirty). Called when
/// the element is created and by every cascade of it, which a `width` or
/// `height` write asks for, and whatever moves the element's computed
/// `aspect-ratio` (#1286). For an `<img>` it keeps the context's `aspect`
/// current instead.
pub(crate) fn sync_replaced_measure(tree: &mut NodeTree, node_id: crate::node::RawNodeId) -> bool {
    let Some(node) = tree.nodes.get(node_id) else {
        return false;
    };
    let Some(taffy_id) = tree.taffy.taffy_of_node(node.id) else {
        return false;
    };
    if node.tag() == Some("img") {
        let want = node.computed_style.aspect_ratio;
        let Some(NodeContext::Image(image)) = tree.taffy.get_node_context_mut(taffy_id) else {
            return false;
        };
        if image.aspect == want {
            return false;
        }
        image.aspect = want;
        let _ = tree.taffy.mark_dirty(taffy_id);
        return true;
    }
    let Some(want) = replaced_context(node) else {
        return false;
    };
    if tree.taffy.get_node_context(taffy_id) == Some(&want) {
        return false;
    }
    let _ = tree.taffy.set_node_context(taffy_id, Some(want));
    true
}
