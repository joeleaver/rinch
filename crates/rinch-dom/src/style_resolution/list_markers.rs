//! List markers for `<li>` items: the `list-item` counter and the marker box
//! `resolve_list_marker` generates (the `::before`/`::after` boxes are in
//! `pseudo`).

use crate::RinchDocument;
use crate::node::RawNodeId;

impl RinchDocument {
    /// Compute the CSS counter value for `list-item` on an `<li>` element.
    ///
    /// Walks siblings to determine the ordinal position of this `<li>`
    /// within its parent `<ol>` or `<ul>`. Returns a map with the
    /// `list-item` counter set to the appropriate value.
    pub(crate) fn compute_list_item_counters(
        &self,
        node_id: RawNodeId,
    ) -> std::collections::HashMap<String, i32> {
        let mut counters = std::collections::HashMap::new();

        let node = match self.tree.nodes.get(node_id) {
            Some(n) => n,
            None => return counters,
        };

        // Only compute for <li> elements
        if node.tag() != Some("li") {
            return counters;
        }

        let parent_id = match node.parent {
            Some(p) => p,
            None => return counters,
        };

        let parent = match self.tree.nodes.get_live(parent_id) {
            Some(n) => n,
            None => return counters,
        };

        // Check start attribute on parent <ol>
        let start = if parent.tag() == Some("ol") {
            parent
                .attributes()
                .get("start")
                .and_then(rinch_core::dom::parse_html_integer)
                .unwrap_or(1)
        } else {
            1
        };

        // Count this <li>'s position among <li> siblings
        let mut count = start;
        for &sibling_id in &parent.children {
            if sibling_id == node_id {
                break;
            }
            if let Some(sibling) = self.tree.nodes.get_live(sibling_id) {
                if sibling.tag() == Some("li") {
                    // Check for value attribute override
                    if let Some(val) = sibling.attributes().get("value") {
                        if let Some(v) = rinch_core::dom::parse_html_integer(val) {
                            count = v.saturating_add(1);
                            continue;
                        }
                    }
                    count = count.saturating_add(1);
                }
            }
        }

        // Check if this <li> has a value attribute
        if let Some(val) = node.attributes().get("value") {
            if let Some(v) = rinch_core::dom::parse_html_integer(val) {
                count = v;
            }
        }

        counters.insert("list-item".to_string(), count);
        counters
    }

    /// Generate a list marker pseudo-element for `<li>` elements.
    ///
    /// If the `<li>` doesn't already have a `::before` pseudo-element from CSS,
    /// this creates a marker span whose text depends on the item's computed
    /// `list-style-type` (#725):
    /// - `disc` → "•", `circle` → "◦", `square` → "▪"
    /// - `decimal` (or any `<ol>`/`<li>` combination not in that set, kept for
    ///   back-compat) → "1. ", "2. ", … via [`Self::compute_list_item_counters`]
    /// - anything else not covered above falls back to the old tag-based
    ///   heuristic (a bullet under `<ul>`, a number under `<ol>`) rather than
    ///   drawing nothing, so an unsupported keyword (`lower-alpha`,
    ///   `upper-roman`, …) still shows *a* marker — tracked for a real
    ///   rendering as a follow-up (alphabetic/roman types aren't even in
    ///   Stylo's servo-build `list-style-type` keyword set for roman numerals).
    /// - `none` → no marker, as before.
    ///
    /// The span carries `rinch-list-marker`, which the UA sheet keys the
    /// marker's own rules on. For `list-style-position: outside` (#1356) it
    /// is taken out of flow there and placed beside the item's first line box
    /// by [`crate::list_marker`]; for `inside` it stays the item's first inline
    /// content.
    ///
    /// Answers whether a marker was generated.
    pub(crate) fn resolve_list_marker(&mut self, node_id: RawNodeId) -> bool {
        let node = match self.tree.nodes.get(node_id) {
            Some(n) => n,
            None => return false,
        };

        // Only process <li> elements.
        if node.tag() != Some("li") {
            return false;
        }

        // Check Stylo's own freshly-cascaded data for `display: list-item`
        // and `list-style-type` together, in one borrow. `node.computed_style`
        // (rinch's own `ComputedStyle`) is NOT yet synced with this cascade —
        // that happens later, in `apply_stylo_styles_to_taffy` — so reading
        // it here would see the *previous* pass's value (`Flex`, rinch's
        // `DisplayValue::default()`, on this node's very first cascade) and
        // suppress every marker's first paint. An author who overrides
        // `display` off `list-item` gets no marker, matching Chrome; one
        // who sets `list-style-type: none` (inherited, so checking the
        // `<li>` covers both an inline override and inheriting it from the
        // parent `<ul>`/`<ol>`) gets none either.
        use style::properties::longhands::list_style_type::computed_value::T as ListStyleType;
        #[derive(Clone, Copy, PartialEq)]
        enum Marker {
            Disc,
            Circle,
            Square,
            Decimal,
            Other,
        }
        let (keyword, inside) = {
            let stylo_data = node.stylo_element_data.borrow();
            match &stylo_data {
                Some(data) => match &data.styles.primary {
                    Some(primary) => {
                        if !primary.get_box().display.is_list_item() {
                            return false;
                        }
                        let kw = &primary.get_list().list_style_type;
                        if *kw == ListStyleType::none() {
                            return false;
                        }
                        // A `<counter-style>` since stylo 0.21 (it was a
                        // keyword enum): the four names this picks a glyph
                        // for, anything else `Other`.
                        let is = |name: &str| kw.is_name(&style::Atom::from(name));
                        let marker = if is("disc") {
                            Marker::Disc
                        } else if is("circle") {
                            Marker::Circle
                        } else if is("square") {
                            Marker::Square
                        } else if is("decimal") {
                            Marker::Decimal
                        } else {
                            Marker::Other
                        };
                        use style::properties::longhands::list_style_position::computed_value::T as Position;
                        let inside = primary.get_list().list_style_position == Position::Inside;
                        (marker, inside)
                    }
                    None => return false,
                },
                None => return false,
            }
        };

        // Skip if already has a pseudo-element child (from CSS ::before)
        let has_pseudo = node.children.iter().any(|&cid| {
            self.tree
                .nodes
                .get(cid)
                .is_some_and(|n| n.is_pseudo_element)
        });
        if has_pseudo {
            return false;
        }

        let parent_id = match node.parent {
            Some(p) => p,
            None => return false,
        };

        let parent_tag = self
            .tree
            .nodes
            .get(parent_id)
            .and_then(|n| n.tag())
            .unwrap_or("");

        if parent_tag != "ol" && parent_tag != "ul" {
            return false; // Not inside a list
        }

        // Pick the marker glyph from the keyword, not just the parent tag
        // (#725's core complaint: `list-style-type` was parsed and ignored).
        // `Decimal`, and any keyword this match doesn't know yet, fall back
        // to the pre-#725 tag-based heuristic.
        //
        // The text is Chrome 156's, measured with the bundled Inter: a
        // number is followed by ". " (an ordinary space), inside or outside.
        // A symbol is drawn by Chrome as a shape, not a glyph. `outside`, the
        // glyph stands alone and `crate::list_marker` centres it where Chrome
        // centres the shape. `inside`, it is followed by an en space and a
        // four-per-em space, which with the bundled Inter's 0.625em bullet
        // come to Chrome's shape and 1em margin (17, 22, 27, 33 and 43px at
        // 12-32px) within a pixel. Text, not an `inline-block` of that width:
        // parley gives an inline box at the start of a paragraph the left-to-
        // right bidi level, which put the marker at the end of an RTL line
        // (review of #2271); text takes the paragraph's level.
        let symbol = match keyword {
            Marker::Disc => Some('\u{2022}'),   // •
            Marker::Circle => Some('\u{25E6}'), // ◦
            Marker::Square => Some('\u{25AA}'), // ▪
            _ if parent_tag == "ol" || keyword == Marker::Decimal => None,
            _ => Some('\u{2022}'),
        };
        let marker_text = match symbol {
            Some(glyph) if inside => format!("{glyph}\u{2002}\u{2005}"),
            Some(glyph) => glyph.to_string(),
            None => {
                let counters = self.compute_list_item_counters(node_id);
                let num = counters.get("list-item").copied().unwrap_or(1);
                format!("{num}. ")
            }
        };

        // Create the marker pseudo-element (an element + text node). It is a
        // `<rinch-marker>`, not a `<span>`, so that no author rule written for
        // the item's children (`li span`, `li > span:first-child`) matches it,
        // as none matches a `::marker` (review of #2271); the UA sheet makes
        // it inherit its font and colour from the item whatever a universal
        // rule says. The attribute is what the UA sheet keys the marker's own
        // rules on (#1356).
        use rinch_core::dom::{DomContent, DomTree};
        let span_id = self.create_element("rinch-marker");
        self.set_attribute(
            span_id,
            "rinch-list-marker",
            if inside { "inside" } else { "outside" },
        );
        let text_node_id = self.create_text(&marker_text);

        // Append text node to span
        {
            let span_raw = span_id.0;
            let text_raw = text_node_id.0;
            self.tree.nodes[text_raw].parent = Some(span_raw);
            self.tree.nodes[span_raw].children.push(text_raw);
            if let (Some(parent_taffy), Some(child_taffy)) = (
                self.tree.taffy.taffy_of_node(span_raw),
                self.tree.taffy.taffy_of_node(text_raw),
            ) {
                let _ = self.tree.taffy.add_child(parent_taffy, child_taffy);
            }
        }

        // Mark as pseudo-element, inherit parent's computed style
        {
            let span_raw = span_id.0;
            self.tree.nodes[span_raw].computed_style =
                self.tree.nodes[node_id].computed_style.clone();
            self.tree.nodes[span_raw].is_pseudo_element = true;
            self.tree.invalidation.style_dirty_nodes.push(span_raw);
            if !inside {
                self.tree.nodes[span_raw].outside_marker =
                    Some(crate::list_marker::OutsideMarker {
                        symbol: symbol.is_some(),
                    });
                self.tree.blocks.outside_markers.push(span_raw);
                self.tree.blocks.has_outside_markers = true;
            }
        }

        // Insert as first child of the <li>
        {
            let span_raw = span_id.0;
            self.tree.nodes[span_raw].parent = Some(node_id);
            self.tree.nodes[node_id].children.insert(0, span_raw);
            self.tree.note_a11y_children(node_id);
            if let (Some(parent_taffy), Some(child_taffy)) = (
                self.tree.taffy.taffy_of_node(node_id),
                self.tree.taffy.taffy_of_node(span_raw),
            ) {
                let _ = self
                    .tree
                    .taffy
                    .insert_child_at_index(parent_taffy, 0, child_taffy);
            }
        }
        true
    }
}
