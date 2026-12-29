//! The read-only text-selection highlight (`user-select: text`), the selection
//! rects a text control's value shares with it (`field_value`), plus small
//! style/px helpers.

use peniko::Fill;
use peniko::color::{AlphaColor, Srgb};
use peniko::kurbo::{Affine, Rect};

use super::painter::Painter;
use crate::node::Node;

/// The translucent wash both selection painters draw.
pub(super) const SELECTION_WASH: (u8, u8, u8, u8) = (51, 154, 240, 100);

/// Paint the selection rectangles `rects` of a layout (the selection `a..b`,
/// byte offsets, either order), whose
/// origin is at `(text_x, text_y)` and whose units are `units` device px each:
/// one rect per line (per visual piece on a line holding a right-to-left run,
/// #1114), from [`crate::text_query::selection_rects_for_layout`] —
/// the editor's rule, so each line's rect is its line box and ends where the
/// next line's begins, the line before a hard break carries a newline's width
/// and a soft-wrapped line runs to its trailing edge (#1106; #1008, #1010,
/// #1024). Two neighbours used to be derived here from the glyph top and a
/// fractional `line_height` (or `1.2 × font-size` in a `<textarea>`), so they
/// overlapped by a pixel — a darker row across a translucent highlight — or
/// left one unpainted. A line the selection carries on past is not extended to
/// the content box's edge: Chrome 155 ends it at its text (a soft wrap's
/// trailing space) or a newline's width, whether or not it is the last.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_selection_rects(
    painter: &mut dyn Painter,
    transform: Affine,
    rects: Vec<(f32, f32, f32, f32)>,
    text_x: f64,
    text_y: f64,
    units: f64,
) {
    let (r, g, bl, al) = SELECTION_WASH;
    let color = AlphaColor::<Srgb>::from_rgba8(r, g, bl, al);
    for (left, top, width, height) in rects {
        let rect = Rect::new(
            text_x + left as f64 * units,
            text_y + top as f64 * units,
            text_x + (left + width) as f64 * units,
            text_y + (top + height) as f64 * units,
        );
        painter.fill_color(Fill::NonZero, transform, color, &rect.into());
    }
}

/// The **read-only** text selection (`user-select: text`) IFC root (or text
/// leaf, #1692) `node` carries — `data-text-sel`, `-start`, `-end`, and `-ranges` when the
/// selection skips runs inside it (`"a-b,c-d"`: text that is hidden or
/// `user-select: none`) — as byte ranges into its laid-out text, clamped to
/// it. Empty when it carries none.
pub(crate) fn read_only_selection(node: &Node) -> Vec<(usize, usize)> {
    if !node.carries_text_selection() {
        return Vec::new();
    }
    // An IFC root's text, or a text leaf's (#1692): its last line ends it.
    let len = match (&node.text_layout, &node.cached_text_parley) {
        (Some(layout), _) => layout.text_content.len(),
        (None, Some(leaf)) => leaf.lines().last().map_or(0, |l| l.text_range().end),
        (None, None) => return Vec::new(),
    };
    let num = |s: &str| s.trim().parse::<usize>().ok().map(|v| v.min(len));
    if let Some(ranges) = node.attributes().get("data-text-sel-ranges") {
        return ranges
            .split(',')
            .filter_map(|r| {
                let (a, b) = r.split_once('-')?;
                Some((num(a)?, num(b)?))
            })
            .filter(|(a, b)| a < b)
            .collect();
    }
    let at = |k: &str| node.attributes().get(k).and_then(num).unwrap_or(0);
    let (a, b) = (at("data-text-sel-start"), at("data-text-sel-end"));
    if a == b {
        Vec::new()
    } else {
        vec![(a.min(b), a.max(b))]
    }
}

/// How far `node`'s read-only selection highlight reaches past its border box,
/// in CSS px: `[left, top, right, bottom]`, never negative. Under a
/// `line-height` smaller than the text, each line's rect is its content area
/// (#1008), and the first and last stand out of the box above and below it, as
/// Chrome 155 paints them; the highlight is the node's own paint, so its damage
/// has to reach that far, or a partial frame leaves stale rows of wash (review
/// of #1706). Zero for a node with no selection.
pub(crate) fn read_only_selection_outsets(node: &Node) -> [f32; 4] {
    let mut o = [0.0_f32; 4];
    let Some(layout) = node.text_layout.as_ref() else {
        return o;
    };
    let selected = read_only_selection(node);
    if selected.is_empty() {
        return o;
    }
    // Where the highlight is painted: moved by the box's scroll (#1707).
    let (ox, oy) = super::ifc_root_content_origin(node);
    let (ox, oy) = (
        ox - node.scroll_offset.0 as f32,
        oy - node.scroll_offset.1 as f32,
    );
    let (w, h) = (node.layout.width, node.layout.height);
    for (left, top, width, height) in selected
        .into_iter()
        .flat_map(|(a, b)| crate::text_query::selection_rects_for_inline(layout, a, b))
    {
        o[0] = o[0].max(-(ox + left));
        o[1] = o[1].max(-(oy + top));
        o[2] = o[2].max(ox + left + width - w);
        o[3] = o[3].max(oy + top + height - h);
    }
    o
}

/// Paint the translucent selection highlight for a **read-only** text selection
/// (`user-select: text`, [`read_only_selection`]) over IFC root `node`'s inline
/// layout, whose content-box origin, less the box's scroll offset (where its
/// text is drawn, #1707), is at device px `(text_x, text_y)`. The
/// layout is in CSS px, so its rects are scaled by `scale` (they were drawn at
/// 1/scale on a HiDPI display). (The editor and `<input>` render their own
/// selections elsewhere; this is only for selecting static, non-editable text.)
pub(super) fn paint_text_selection_highlight(
    node: &Node,
    painter: &mut dyn Painter,
    scale: f64,
    text_x: f64,
    text_y: f64,
    transform: Affine,
) {
    let Some(layout) = node.text_layout.as_ref() else {
        return;
    };
    for (a, b) in read_only_selection(node) {
        // Where the text is drawn: moved by a relative inline element (#1425).
        // Its `<img>`s tint themselves as they are drawn
        // ([`selected_image_tint`], #3853).
        paint_selection_rects(
            painter,
            transform,
            crate::text_query::text_selection_rects_for_inline(layout, a, b),
            text_x,
            text_y,
            scale,
        );
    }
}

/// How far up and down `node`'s selection tint reaches when it is an `<img>`
/// its IFC root's read-only selection holds (#3853), in CSS px from the top of
/// its border box ([`crate::text_query::selected_image_stretch`]); `None` for
/// any other node. `get` looks a node up. The image paints the tint and counts
/// it as its own ink.
#[inline]
pub(crate) fn selected_image_tint<'a>(
    node: &Node,
    get: impl Fn(crate::node::RawNodeId) -> Option<&'a Node>,
) -> Option<(f32, f32)> {
    // Nearly every box is on no line: asked before its tag is compared.
    let root = node.ifc_root?;
    if node.tag() != Some("img") {
        return None;
    }
    image_tint_in(node, get(root)?)
}

/// [`selected_image_tint`] of the `<img>` `node`, on a line of `root`.
fn image_tint_in(node: &Node, root: &Node) -> Option<(f32, f32)> {
    let selected = read_only_selection(root);
    if selected.is_empty() {
        return None;
    }
    crate::text_query::selected_image_stretch(
        root.text_layout.as_ref()?,
        &selected,
        node.id,
        node.layout.y,
        node.layout.height,
    )
}

/// The `<img>`s of IFC root `root` whose selection tint is not the one the
/// last paint drew ([`PaintDamage::painted_image_tints`](crate::PaintDamage)):
/// gained, lost, or on a line box that changed. Each is damage of its own: it
/// may be drawn far from its root (#3866).
pub(crate) fn changed_image_tints(
    tree: &crate::node::NodeTree,
    root: crate::node::RawNodeId,
) -> Vec<crate::node::RawNodeId> {
    let Some(node) = tree.nodes.get(root) else {
        return Vec::new();
    };
    let Some(layout) = node.text_layout.as_ref() else {
        return Vec::new();
    };
    if layout.image_boxes.is_empty() {
        return Vec::new();
    }
    let selected = read_only_selection(node);
    let painted = &tree.damage.painted_image_tints;
    if selected.is_empty() && painted.is_empty() {
        return Vec::new();
    }
    layout
        .image_boxes
        .iter()
        .copied()
        .filter(|&id| {
            let now = tree
                .get_live(id)
                .filter(|_| !selected.is_empty())
                .and_then(|n| {
                    let (y, h) = (n.layout.y, n.layout.height);
                    crate::text_query::selected_image_stretch(layout, &selected, id, y, h)
                });
            now != painted.get(&id).copied()
        })
        .collect()
}

/// [`paint_text_selection_highlight`] for a text leaf `node` (a flex or grid
/// container's own text, #1692), whose layout's origin is at device px
/// `(text_x, text_y)`. Its text is measured by its element's font, as the
/// selection rects a query reads are (#3829).
pub(super) fn paint_text_leaf_selection_highlight(
    tree: &crate::node::NodeTree,
    node: &Node,
    painter: &mut dyn Painter,
    scale: f64,
    text_x: f64,
    text_y: f64,
    transform: Affine,
) {
    let Some(layout) = node.cached_text_parley.as_deref() else {
        return;
    };
    let area = crate::text_query::leaf_content_area(node, |id| tree.get_live(id));
    for (a, b) in read_only_selection(node) {
        paint_selection_rects(
            painter,
            transform,
            crate::text_query::selection_rects_for_leaf(layout, a, b, area),
            text_x,
            text_y,
            scale,
        );
    }
}

/// Get a CSS style property value from inline styles.
///
/// Parse an inline style property from a node's style attribute.
/// Most properties should be read from `node.computed_style` directly.
///
/// Through `rinch_core::dom::split_declarations`, the workspace's one
/// inline-style parser (#670), so a `;` or `:` inside a quoted or bracketed
/// value is part of that value here too.
///
/// `property` is matched ASCII case-insensitively — unless it is a custom
/// property, which CSS compares exactly — through the same
/// [`rinch_core::dom::normalize_property_name`] the parser applies to the names
/// it reads out (#711).
///
/// That also changed what a **duplicate** answers: this used to return the
/// first matching declaration and now returns the **last**, because the parser
/// collapses a repeated property there. The new answer is the browser's —
/// measured in Chrome 150, `getPropertyValue` on
/// `user-select: none; user-select: text` is `"text"` — and no caller was
/// affected, since this function has none.
#[allow(dead_code)]
pub(super) fn get_style_property(node: &Node, property: &str) -> Option<String> {
    let source = node.attributes().get("style")?;
    let property = rinch_core::dom::normalize_property_name(property);
    rinch_core::dom::split_declarations(source)
        .into_iter()
        .find(|(key, _)| key.as_str() == &*property)
        .map(|(_, value)| value)
}

/// Parse a pixel value like "10px" or "10" to f32.
#[allow(dead_code)]
pub(super) fn parse_px(value: &str) -> Option<f32> {
    let v = value.trim().strip_suffix("px").unwrap_or(value.trim());
    v.parse().ok()
}

impl crate::RinchDocument {
    /// Write IFC root `node`'s read-only selection highlight: `ranges` of its
    /// laid-out text (none to clear), as the `data-text-sel*` attributes
    /// `read_only_selection` reads, and mark it for repaint. The app's
    /// selection calls it only for the roots whose part changed; each call is
    /// one `read_only_selection_writes`.
    pub fn set_read_only_selection(
        &mut self,
        node: crate::node::RawNodeId,
        ranges: &[(usize, usize)],
    ) {
        // The highlight and its damage are measured from the glyphs: an
        // evicted root's are shaped again, and it is not evicted while it
        // carries a selection (`text_residency`).
        crate::text_residency::ensure_shaped(&self.tree, node);
        if let Some(n) = self.tree.nodes.get_mut(node) {
            match (ranges.first(), ranges.last()) {
                (Some(&(start, _)), Some(&(_, end))) => {
                    n.write_attribute("data-text-sel", "true");
                    n.write_attribute("data-text-sel-start", &start.to_string());
                    n.write_attribute("data-text-sel-end", &end.to_string());
                    if ranges.len() > 1 {
                        let list: Vec<String> =
                            ranges.iter().map(|(a, b)| format!("{a}-{b}")).collect();
                        n.write_attribute("data-text-sel-ranges", &list.join(","));
                    } else {
                        n.erase_attribute("data-text-sel-ranges");
                    }
                }
                _ => {
                    n.erase_attribute("data-text-sel");
                    n.erase_attribute("data-text-sel-start");
                    n.erase_attribute("data-text-sel-end");
                    n.erase_attribute("data-text-sel-ranges");
                }
            }
        }
        // The highlight is painted from these attributes on the IFC root, so
        // the root is the damage — and each `<img>` whose tint changed.
        self.tree.mark_paint_dirty(node);
        for img in changed_image_tints(&self.tree, node) {
            self.tree.mark_paint_dirty(img);
        }
        self.tree
            .perf
            .bump(crate::perf::Counter::ReadOnlySelectionWrites);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_px() {
        assert_eq!(parse_px("10px"), Some(10.0));
        assert_eq!(parse_px("10"), Some(10.0));
        assert_eq!(parse_px("0"), Some(0.0));
        assert_eq!(parse_px("abc"), None);
    }

    /// A `;` or `:` inside a quoted or bracketed value is part of that value,
    /// here as everywhere else (#670): `get_style_property` reads through
    /// `rinch_core::dom::split_declarations` rather than its own `split(';')`.
    ///
    /// The `padding` is what discriminates. Splitting on a bare `;` cuts the
    /// `url()` in two and leaves `base64,AAA=) no-repeat` as a "part" with no
    /// `:` — which is then skipped, so the *following* declaration is still
    /// found and a fixture that only asked for `padding` would pass against
    /// the naive reader. The `background` assertion is the one that fails.
    #[test]
    fn get_style_property_does_not_split_inside_a_url() {
        let guard = style::shared_lock::SharedRwLock::new();
        let mut node = Node::element(0, "div", guard);
        node.write_attribute(
            "style",
            "background: url(data:image/png;base64,AAA=) no-repeat; padding: 4px",
        );

        assert_eq!(
            get_style_property(&node, "background").as_deref(),
            Some("url(data:image/png;base64,AAA=) no-repeat")
        );
        assert_eq!(get_style_property(&node, "padding").as_deref(), Some("4px"));
        assert_eq!(get_style_property(&node, "color"), None);
    }

    /// The name the caller asks for is matched ASCII case-insensitively, like
    /// CSSOM's `getPropertyValue` — but a custom property is matched exactly
    /// (#711). Both halves are needed: an unconditional lowercase passes the
    /// first and fails the second.
    ///
    /// Kills the mutant that drops `normalize_property_name` from
    /// `get_style_property`, and the one that applies it to every name.
    #[test]
    fn get_style_property_matches_a_name_the_way_css_compares_it() {
        let guard = style::shared_lock::SharedRwLock::new();
        let mut node = Node::element(0, "div", guard);
        node.write_attribute("style", "USER-SELECT: none; --Foo: 1px; --foo: 2px");

        assert_eq!(
            get_style_property(&node, "user-select").as_deref(),
            Some("none")
        );
        assert_eq!(
            get_style_property(&node, "USER-select").as_deref(),
            Some("none")
        );
        assert_eq!(get_style_property(&node, "--Foo").as_deref(), Some("1px"));
        assert_eq!(get_style_property(&node, "--foo").as_deref(), Some("2px"));
    }

    /// A property declared twice answers its **last** value, which is CSSOM's
    /// rule — measured in Chrome 150, `getPropertyValue` on
    /// `user-select: none; user-select: text` is `"text"`. The pre-#670 reader
    /// returned the first match; this is what says which one it is now (#706
    /// review, F3).
    #[test]
    fn get_style_property_answers_the_last_of_a_duplicate() {
        let guard = style::shared_lock::SharedRwLock::new();
        let mut node = Node::element(0, "div", guard);
        node.write_attribute("style", "user-select: none; gap: 4px; user-select: text");
        assert_eq!(
            get_style_property(&node, "user-select").as_deref(),
            Some("text")
        );
    }
}
