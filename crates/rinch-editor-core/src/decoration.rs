//! Decorations — view-side annotations that are **rendered but never part of the
//! document**.
//!
//! The placeholder shown in an empty editor (design A8), the IME composition
//! preedit (M6), a search highlight, a spellcheck squiggle, and a remote
//! collaborator's caret (M9) are all decorations: they are computed *from*
//! [`EditorState`] but live outside the `doc`, so they never flow through a
//! [`Step`](crate::transform::Step) and never corrupt the model. The view treats
//! the [`DecorationSet`] as a first-class input and diffs `prev` vs `next`
//! decorations **independently of the document diff** (design A4) — a transaction
//! that changes only decorations (an IME preedit keystroke, a spellchecker
//! reporting a new misspelling) still produces a visible update with zero
//! document churn.
//!
//! Plugins contribute decorations through
//! [`Plugin::decorations`](crate::plugin::Plugin::decorations); the state
//! aggregates them in
//! [`EditorState::decorations`](crate::state::EditorState::decorations).
//!
//! # Mapping through document changes
//!
//! A [`DecorationSet`] is **not** stored and remapped by the core the way a
//! [`Selection`](crate::Selection) is. `EditorState::decorations()` calls every
//! plugin's `decorations(&self)` afresh for the state being rendered, so the set
//! the view sees is always recomputed against the *current* document. There is
//! therefore no position mapping to get wrong inside the core — and, by the same
//! token, **mapping is the plugin's responsibility**: a plugin that caches
//! ranges across transactions (a spellchecker that does not want to re-scan the
//! whole document on every keystroke) must map its own cached positions through
//! `tr.mapping()` in [`Plugin::apply`](crate::plugin::Plugin::apply) — exactly as
//! it would for any other position it holds — and hand out the mapped ranges from
//! `decorations`. A plugin that derives its ranges from the document each time
//! (the placeholder plugin, a plugin that scans `state.doc`) needs to do nothing.
//!
//! **Scope:** [`Widget`] decorations (the placeholder), [`Inline`] decorations
//! (a class applied to a document range — spellcheck squiggles, search
//! highlights) and [`Node`] decorations (a class and attributes on one whole
//! node's own host element — the block the caret is in, a block an outline has
//! folded). The
//! enum is `#[non_exhaustive]`: another kind may be added, so a `match` on it
//! outside this crate needs a `_` arm.
//!
//! # Which node a node decoration names
//!
//! [`Decoration::Node`] spans exactly one node: `from` is the position
//! immediately before it and `to` the position immediately after it
//! (`from + node.node_size()`), as in ProseMirror. Any node but the document
//! itself and a text node can be named: a textblock, a container (a list, a
//! list item, a quote, a table, a row, a cell), a block or inline leaf (a
//! horizontal rule, an image, a hard break, a node a node view draws). A range
//! that does not span exactly one such node draws **nothing** — it is never
//! widened or narrowed to the nearest one — so a plugin that caches positions
//! has to keep both ends right (map `from` with a bias of `1` and `to` with
//! `-1`, so that content inserted beside the node stays outside the range).
//!
//! # What a node decoration may carry
//!
//! [`Decoration::node_with_attrs`] takes the attributes to put on the element:
//! `class`, `style`, `title`, `role`, any `aria-*` and an app's own `data-*`
//! ([`is_node_decoration_attr`] is the rule). Everything else is **left out,
//! with a warning** in the log, once per name: an event attribute, `id`,
//! `contenteditable`, `draggable`, `href`, `src`, and every `data-*` name rinch
//! itself reads or writes
//! ([`is_reserved_data_attr`](crate::schema::is_reserved_data_attr)), so a
//! decoration can never switch on something the view or the runtime acts on.
//! Two of the names allowed do have an effect of their own, as on any element:
//! assistive technology reads `role` and `aria-*` (`aria-hidden`,
//! `aria-disabled`), and `title` gives a tooltip.
//! There is no `nodeName`: a decoration does not change the element's tag.
//!
//! While the decoration is there:
//!
//! - `class` words are added to the element's own, and to each other;
//! - `style` declarations are written after the element's own (an indent, an
//!   alignment, a table's columns) and after those of earlier decorations, so
//!   the later one wins per property, by CSS's own rule (an earlier
//!   `!important` still beats a later plain one);
//! - any other attribute replaces the element's own value, and that of an
//!   earlier decoration.
//!
//! "Later" is draw order: a set's order, and the plugins' order across sets.
//! When the decoration goes, the element has its own value back. None of it is
//! in the document, so none of it is saved, copied or sent to a peer.
//!
//! [`EditorState`]: crate::state::EditorState
//! [`Inline`]: Decoration::Inline
//! [`Node`]: Decoration::Node

use crate::model::{AttrValue, Attrs};
use crate::pos::Pos;
use crate::schema::is_app_data_attr;
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

/// One decoration: a [`Decoration::Widget`] anchored at a single position, a
/// [`Decoration::Inline`] styling a range of the document, or a
/// [`Decoration::Node`] styling one whole node (see the module docs).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Decoration {
    /// A widget anchored at a single document position, drawn *between* content
    /// and never selectable. Used for the empty-editor placeholder now, and for
    /// the IME preedit / collaborator carets in later milestones.
    Widget {
        /// The document position the widget is anchored at.
        pos: Pos,
        /// Draw bias when content or another widget shares this position: a
        /// negative `side` draws before, a positive `side` after. Mirrors
        /// ProseMirror's widget `side`.
        side: i32,
        /// The renderer-agnostic widget payload.
        widget: Widget,
    },
    /// Styling applied to the text in `[from, to)` without touching the document
    /// — the spellcheck squiggle and the search highlight.
    ///
    /// `attrs` is renderer-agnostic; the view reads **`class`** (a space-separated
    /// CSS class list, exactly as the HTML attribute) and puts it on the host
    /// element(s) it wraps the decorated text in, so the same decoration is styled
    /// by ordinary CSS on the web backend and by the same cascade on the native
    /// one. An empty range (`from == to`) draws nothing — use a
    /// [`Decoration::Widget`] for a zero-width marker.
    Inline {
        /// The first position of the decorated range (inclusive).
        from: Pos,
        /// The position just past the decorated range (exclusive).
        to: Pos,
        /// Renderer-agnostic attributes; `class` is the one the view honours.
        attrs: Attrs,
    },
    /// Styling applied to the host element of the one node spanning
    /// `[from, to)`, without touching the document.
    ///
    /// `class` is a space-separated CSS class list, whose words are added to the
    /// element's own `class` attribute. Several decorations of one node add the
    /// union of their words; a word the element already had is left alone, and only
    /// the words decorations added are taken off again. See the module docs for
    /// which nodes can be named and what a range that spans none does.
    ///
    /// `attrs` are the other attributes, built by
    /// [`Decoration::node_with_attrs`]; see the module docs for which a
    /// decoration may carry and how they merge. An attribute that belongs to
    /// the content goes on the node itself
    /// ([`NodeSpec::data_attrs`](crate::schema::NodeSpec::data_attrs)).
    #[non_exhaustive]
    Node {
        /// The position immediately before the node.
        from: Pos,
        /// The position immediately after the node.
        to: Pos,
        /// The space-separated CSS class list.
        class: String,
        /// The attributes beside `class`, each a string. The view reads them
        /// through [`Decoration::node_attrs`].
        attrs: Attrs,
    },
}

impl Decoration {
    /// A [`Decoration::Widget`] at `pos`.
    pub fn widget(pos: Pos, side: i32, widget: Widget) -> Decoration {
        Decoration::Widget { pos, side, widget }
    }

    /// A [`Decoration::Inline`] over `[from, to)`.
    ///
    /// The range is normalised, so a caller that computed its ends in either
    /// order gets the same decoration.
    pub fn inline(from: Pos, to: Pos, attrs: Attrs) -> Decoration {
        let (from, to) = if from.0 <= to.0 {
            (from, to)
        } else {
            (to, from)
        };
        Decoration::Inline { from, to, attrs }
    }

    /// A [`Decoration::Node`] on the node spanning `[from, to)`: the positions
    /// immediately before and after it (`to = from + node.node_size()`).
    ///
    /// The ends are put in order, as for [`Decoration::inline`]. Nothing checks
    /// here that they span a node; one that does not is simply not drawn.
    pub fn node(from: Pos, to: Pos, class: impl Into<String>) -> Decoration {
        let (from, to) = if from.0 <= to.0 {
            (from, to)
        } else {
            (to, from)
        };
        Decoration::Node {
            from,
            to,
            class: class.into(),
            attrs: Attrs::new(),
        }
    }

    /// [`Decoration::node`] with attributes: `class`, `style`, `title`, `role`,
    /// `aria-*` and an app's `data-*`, by their lowercase HTML names.
    ///
    /// ```
    /// # use rinch_editor_core::{Attrs, Decoration, Pos};
    /// let attrs = Attrs::new()
    ///     .with("class", "comment")
    ///     .with("style", "background: #fff3bf")
    ///     .with("data-thread", "17");
    /// let d = Decoration::node_with_attrs(Pos(0), Pos(7), attrs);
    /// assert_eq!(d.node_class(), Some("comment"));
    /// ```
    ///
    /// A name [`is_node_decoration_attr`] refuses is left out, with a warning
    /// in the log the first time; the rest of the decoration stands. A number
    /// or a boolean is written as its text (`aria-expanded="false"`), and a
    /// null is no attribute. The module docs say how values merge.
    pub fn node_with_attrs(from: Pos, to: Pos, attrs: Attrs) -> Decoration {
        let mut class = String::new();
        let mut kept = Vec::new();
        for (name, value) in attrs.iter() {
            if !is_node_decoration_attr(name) {
                warn_refused(name);
                continue;
            }
            let value = match value {
                AttrValue::Str(s) => s.to_string(),
                AttrValue::Int(i) => i.to_string(),
                AttrValue::Bool(b) => b.to_string(),
                AttrValue::Null => continue,
            };
            if name == "class" {
                class = value;
            } else {
                kept.push((name.to_string(), value));
            }
        }
        let mut decoration = Decoration::node(from, to, class);
        if let Decoration::Node { attrs, .. } = &mut decoration {
            *attrs = kept.into_iter().collect();
        }
        decoration
    }

    /// The (single) document position this decoration is anchored at. For a
    /// widget, the position it is drawn at; for an inline or node decoration,
    /// the start of its range.
    pub fn pos(&self) -> Pos {
        match self {
            Decoration::Widget { pos, .. } => *pos,
            Decoration::Inline { from, .. } | Decoration::Node { from, .. } => *from,
        }
    }

    /// The range this decoration covers: `[from, to)` for an inline or node
    /// decoration, the empty range at its anchor for a widget.
    pub fn range(&self) -> (Pos, Pos) {
        match self {
            Decoration::Widget { pos, .. } => (*pos, *pos),
            Decoration::Inline { from, to, .. } | Decoration::Node { from, to, .. } => (*from, *to),
        }
    }

    /// The CSS class list of a non-empty [`Decoration::Inline`]; `None` for a
    /// widget, for an inline decoration with no `class` attr, and for one whose
    /// range is empty (nothing to wrap). The view's whole read of an inline
    /// decoration goes through this, so it never matches the enum.
    pub fn inline_class(&self) -> Option<&str> {
        match self {
            Decoration::Inline { from, to, attrs } if from.0 < to.0 => {
                attrs.get_str("class").filter(|c| !c.trim().is_empty())
            }
            _ => None,
        }
    }

    /// The CSS class list of a [`Decoration::Node`]; `None` for any other
    /// kind, for a node decoration with a blank class list, and for
    /// an empty range (no node is that small). Whether the range spans a node
    /// is for the view, which has the document, to decide.
    pub fn node_class(&self) -> Option<&str> {
        match self {
            Decoration::Node {
                from, to, class, ..
            } if from.0 < to.0 => Some(class.as_str()).filter(|c| !c.trim().is_empty()),
            _ => None,
        }
    }

    /// The attributes of a [`Decoration::Node`] beside its class, as `(name,
    /// value)` in name order; none for any other kind and for an empty range.
    /// Only names [`is_node_decoration_attr`] allows, whatever was written into
    /// the variant's field.
    pub fn node_attrs(&self) -> impl Iterator<Item = (&str, &str)> {
        let attrs = match self {
            Decoration::Node {
                from, to, attrs, ..
            } if from.0 < to.0 => Some(attrs),
            _ => None,
        };
        attrs
            .into_iter()
            .flat_map(Attrs::iter)
            .filter(|(name, _)| *name != "class" && is_node_decoration_attr(name))
            .filter_map(|(name, value)| Some((name, value.as_str()?)))
    }

    /// This decoration's placeholder prompt text, if it is a
    /// [`Widget::Placeholder`]; `None` otherwise (other widget kinds, and inline
    /// and node decorations). Lets the view pull the placeholder out of a
    /// [`DecorationSet`] without matching the enum.
    pub fn as_placeholder(&self) -> Option<&str> {
        match self {
            Decoration::Widget {
                widget: Widget::Placeholder(text),
                ..
            } => Some(text),
            Decoration::Inline { .. } | Decoration::Node { .. } => None,
        }
    }
}

/// Whether a node decoration may carry the attribute `name`: `class`, `style`,
/// `title`, `role`, an `aria-*` name (ASCII lowercase letters), or a `data-*`
/// name an app may use ([`is_app_data_attr`]: valid, and not reserved by
/// rinch). Names are compared as written, so `Title` is refused.
pub fn is_node_decoration_attr(name: &str) -> bool {
    matches!(name, "class" | "style" | "title" | "role")
        || name
            .strip_prefix("aria-")
            .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_lowercase()))
        || is_app_data_attr(name)
}

/// Log that a decoration's attribute was left out: once per name, since a
/// plugin builds its decorations again on every transaction.
fn warn_refused(name: &str) {
    /// Names remembered, so a plugin that makes names up cannot grow the set
    /// (or the log) without end.
    const MOST: usize = 64;
    thread_local! {
        static WARNED: RefCell<BTreeSet<String>> = const { RefCell::new(BTreeSet::new()) };
    }
    let first = WARNED.with_borrow_mut(|warned| {
        warned.len() < MOST && !warned.contains(name) && warned.insert(name.to_string())
    });
    if first {
        tracing::warn!(
            "node decoration: attribute {name:?} left out; one may carry class, style, title, \
             role, aria-* and data-* names rinch does not reserve"
        );
    }
}

/// The renderer-agnostic content of a [`Decoration::Widget`]. The view maps each
/// variant onto host nodes; the core never references a renderer. Grows in later
/// milestones (M6 IME preedit, M9 collaborator caret).
#[derive(Clone, Debug, PartialEq)]
pub enum Widget {
    /// Dimmed prompt text shown when the editor is empty (design A8). Shared from
    /// the placeholder plugin's config, so cloning a `DecorationSet` is cheap.
    Placeholder(Rc<str>),
}

/// An ordered collection of [`Decoration`]s for one editor state — the view's
/// decoration input. Cheap to clone and compare (`PartialEq`) so the view can
/// diff `prev` against `next`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DecorationSet {
    decorations: Vec<Decoration>,
}

impl DecorationSet {
    /// The empty set.
    pub fn empty() -> DecorationSet {
        DecorationSet::default()
    }

    /// A set wrapping the given decorations (in draw order).
    pub fn new(decorations: Vec<Decoration>) -> DecorationSet {
        DecorationSet { decorations }
    }

    /// True if there are no decorations.
    pub fn is_empty(&self) -> bool {
        self.decorations.is_empty()
    }

    /// The number of decorations.
    pub fn len(&self) -> usize {
        self.decorations.len()
    }

    /// Iterate the decorations in draw order.
    pub fn iter(&self) -> std::slice::Iter<'_, Decoration> {
        self.decorations.iter()
    }

    /// Append one decoration.
    pub fn push(&mut self, decoration: Decoration) {
        self.decorations.push(decoration);
    }

    /// Merge `other`'s decorations into this set (used to aggregate plugins'
    /// contributions in [`EditorState::decorations`](crate::state::EditorState::decorations)).
    pub fn merge(&mut self, other: DecorationSet) {
        self.decorations.extend(other.decorations);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_set_has_no_decorations() {
        let set = DecorationSet::empty();
        assert!(set.is_empty());
        assert_eq!(set.len(), 0);
        assert_eq!(set.iter().count(), 0);
    }

    #[test]
    fn widget_decoration_records_pos_and_payload() {
        let d = Decoration::widget(Pos(1), 0, Widget::Placeholder(Rc::from("Type here…")));
        assert_eq!(d.pos(), Pos(1));
        match &d {
            Decoration::Widget { widget, side, .. } => {
                assert_eq!(*side, 0);
                assert_eq!(*widget, Widget::Placeholder(Rc::from("Type here…")));
            }
            other => panic!("expected a widget, got {other:?}"),
        }
    }

    #[test]
    fn push_and_merge_accumulate_in_order() {
        let mut set = DecorationSet::empty();
        set.push(Decoration::widget(
            Pos(1),
            0,
            Widget::Placeholder(Rc::from("a")),
        ));
        let mut other = DecorationSet::empty();
        other.push(Decoration::widget(
            Pos(2),
            -1,
            Widget::Placeholder(Rc::from("b")),
        ));
        set.merge(other);
        assert_eq!(set.len(), 2);
        let positions: Vec<Pos> = set.iter().map(|d| d.pos()).collect();
        assert_eq!(positions, vec![Pos(1), Pos(2)]);
    }

    #[test]
    fn sets_compare_structurally_for_diffing() {
        let a = DecorationSet::new(vec![Decoration::widget(
            Pos(1),
            0,
            Widget::Placeholder(Rc::from("x")),
        )]);
        let b = DecorationSet::new(vec![Decoration::widget(
            Pos(1),
            0,
            Widget::Placeholder(Rc::from("x")),
        )]);
        let c = DecorationSet::new(vec![Decoration::widget(
            Pos(2),
            0,
            Widget::Placeholder(Rc::from("x")),
        )]);
        assert_eq!(a, b);
        assert_ne!(a, c);
    }

    /// `class` is the one attr the view reads, so build an inline decoration the
    /// way a consumer plugin would.
    fn classed(from: usize, to: usize, class: &str) -> Decoration {
        let mut attrs = Attrs::new();
        attrs = attrs.with("class", class);
        Decoration::inline(Pos(from), Pos(to), attrs)
    }

    #[test]
    fn inline_decoration_records_its_range_and_class() {
        let d = classed(3, 9, "pm-spell-error");
        assert_eq!(d.pos(), Pos(3));
        assert_eq!(d.range(), (Pos(3), Pos(9)));
        assert_eq!(d.inline_class(), Some("pm-spell-error"));
        // An inline decoration is not a placeholder, and a widget has no class.
        assert_eq!(d.as_placeholder(), None);
        let w = Decoration::widget(Pos(1), 0, Widget::Placeholder(Rc::from("x")));
        assert_eq!(w.inline_class(), None);
        assert_eq!(w.range(), (Pos(1), Pos(1)));
    }

    #[test]
    fn inline_range_is_normalised() {
        assert_eq!(classed(9, 3, "c").range(), (Pos(3), Pos(9)));
        assert_eq!(classed(9, 3, "c"), classed(3, 9, "c"));
    }

    #[test]
    fn an_inline_decoration_with_nothing_to_draw_has_no_class() {
        // Empty range: there is no text to wrap, so the view must skip it.
        assert_eq!(classed(4, 4, "pm-spell-error").inline_class(), None);
        // No `class` attr, and a blank one, are both nothing to apply.
        assert_eq!(
            Decoration::inline(Pos(0), Pos(2), Attrs::new()).inline_class(),
            None
        );
        assert_eq!(classed(0, 2, "   ").inline_class(), None);
    }

    #[test]
    fn node_decoration_records_its_range_and_class() {
        let d = Decoration::node(Pos(0), Pos(7), "current");
        assert_eq!(d.pos(), Pos(0));
        assert_eq!(d.range(), (Pos(0), Pos(7)));
        assert_eq!(d.node_class(), Some("current"));
        // The two classed kinds are told apart, and neither is a placeholder.
        assert_eq!(d.inline_class(), None);
        assert_eq!(d.as_placeholder(), None);
        assert_eq!(classed(0, 7, "current").node_class(), None);
        assert_ne!(d, classed(0, 7, "current"));
        assert_eq!(Decoration::node(Pos(7), Pos(0), "current"), d);
    }

    #[test]
    fn a_node_decoration_with_nothing_to_draw_has_no_class() {
        assert_eq!(Decoration::node(Pos(0), Pos(2), "  ").node_class(), None);
        assert_eq!(Decoration::node(Pos(0), Pos(2), "").node_class(), None);
        assert_eq!(Decoration::node(Pos(3), Pos(3), "c").node_class(), None);
    }

    #[test]
    fn a_node_decoration_carries_only_the_attributes_it_may() {
        for name in [
            "class",
            "style",
            "title",
            "role",
            "aria-label",
            "aria-hidden",
            "data-thread",
            "data-x.y",
        ] {
            assert!(is_node_decoration_attr(name), "{name}");
        }
        for name in [
            "",
            "id",
            "nodeName",
            "contenteditable",
            "draggable",
            "href",
            "src",
            "hidden",
            "tabindex",
            "dir",
            "onclick",
            "onmouseover",
            // Not the lowercase names, or no names at all.
            "Title",
            "STYLE",
            "aria-",
            "aria-Label",
            "aria-x y",
            "data-",
            "data-Thread",
            "data-a b",
            // rinch's own.
            "data-rid",
            "data-onmousedown",
            "data-pm-type",
            "data-pm-node-view",
            "data-rinch-clip",
            "data-checked",
            "data-type",
            "data-nofocus",
            "data-drag-window",
            "data-tcm-item",
        ] {
            assert!(!is_node_decoration_attr(name), "{name}");
            let attrs = Attrs::new().with(name, "v").with("title", "kept");
            let d = Decoration::node_with_attrs(Pos(0), Pos(3), attrs);
            assert_eq!(d.node_attrs().collect::<Vec<_>>(), [("title", "kept")]);
            assert_eq!(d.node_class(), None);
        }
        // Written past the constructor, a refused name is still not read.
        let mut d = Decoration::node(Pos(0), Pos(3), "c");
        if let Decoration::Node { attrs, .. } = &mut d {
            *attrs = Attrs::new().with("onclick", "x").with("class", "y");
        }
        assert_eq!(d.node_attrs().count(), 0);
        assert_eq!(d.node_class(), Some("c"));
    }

    #[test]
    fn a_node_decorations_attributes_are_read_as_text() {
        let attrs = Attrs::new()
            .with("class", "a b")
            .with("aria-level", 2)
            .with("aria-expanded", false)
            .with("title", AttrValue::Null)
            .with("data-empty", "");
        let d = Decoration::node_with_attrs(Pos(7), Pos(0), attrs.clone());
        assert_eq!(d.range(), (Pos(0), Pos(7)));
        assert_eq!(d.node_class(), Some("a b"));
        assert_eq!(
            d.node_attrs().collect::<Vec<_>>(),
            [
                ("aria-expanded", "false"),
                ("aria-level", "2"),
                ("data-empty", "")
            ]
        );
        let only_class =
            Decoration::node_with_attrs(Pos(0), Pos(7), Attrs::new().with("class", "a b"));
        assert_eq!(only_class, Decoration::node(Pos(0), Pos(7), "a b"));
        assert_ne!(only_class, d);
        // An empty range names no node, and no other kind has any.
        let empty = Decoration::node_with_attrs(Pos(3), Pos(3), attrs.clone());
        assert_eq!(empty.node_attrs().count(), 0);
        assert_eq!(
            Decoration::inline(Pos(0), Pos(7), attrs)
                .node_attrs()
                .count(),
            0
        );
    }

    #[test]
    fn inline_sets_compare_structurally_for_diffing() {
        // The view's whole decoration diff is this comparison (design A4): a
        // spellchecker that reports the same misspellings must produce an equal
        // set, and a moved range an unequal one.
        let a = DecorationSet::new(vec![classed(3, 9, "pm-spell-error")]);
        let b = DecorationSet::new(vec![classed(3, 9, "pm-spell-error")]);
        let moved = DecorationSet::new(vec![classed(4, 10, "pm-spell-error")]);
        let reclassed = DecorationSet::new(vec![classed(3, 9, "pm-grammar-error")]);
        assert_eq!(a, b);
        assert_ne!(a, moved);
        assert_ne!(a, reclassed);
    }

    #[test]
    fn widgets_and_inlines_merge_into_one_set_in_order() {
        let mut set = DecorationSet::new(vec![Decoration::widget(
            Pos(1),
            0,
            Widget::Placeholder(Rc::from("a")),
        )]);
        set.merge(DecorationSet::new(vec![
            classed(2, 5, "pm-spell-error"),
            classed(8, 11, "pm-spell-error"),
        ]));
        assert_eq!(set.len(), 3);
        // The placeholder is still findable past the inline decorations, and the
        // inline ones are findable past the widget.
        assert_eq!(set.iter().find_map(|d| d.as_placeholder()), Some("a"));
        let ranges: Vec<(Pos, Pos)> = set
            .iter()
            .filter(|d| d.inline_class().is_some())
            .map(|d| d.range())
            .collect();
        assert_eq!(ranges, vec![(Pos(2), Pos(5)), (Pos(8), Pos(11))]);
    }
}
