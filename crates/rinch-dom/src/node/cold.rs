//! A node's **cold** state: what only a few kinds of node ever hold, kept out
//! of line so every other node does not pay for it.
//!
//! Every [`Node`] lives in one `slab::Slab<Node>`, so each byte of `Node` is
//! paid by every element, text node and comment in the document — tens of
//! thousands of them in a long list or editor document. Two groups of fields
//! were large and used by almost no node:
//!
//! * [`FormCaches`] — the shaping caches of form controls, about 630 bytes
//!   (a parley `Layout` alone is about 500), on a handful of `<input>`,
//!   `<textarea>` and `<select>` elements per page. Behind a
//!   [`OnceCell`]`<Box<_>>`: allocated on a control's first write through
//!   `&Node`, as the `Cell`s it replaces were written.
//! * [`RareLayout`] — the static-position hints of out-of-flow boxes, an
//!   anonymous block box's out-of-flow members, `-webkit-line-clamp` results
//!   and an empty `<li>`'s marker line. Behind an `Option<Box<_>>`, written
//!   only through [`Node::set_rare_layout`], which allocates only for a value
//!   that is not the default and drops the box once everything in it is back
//!   to the default.
//!
//! The node's size, what was moved here and the test that pins it:
//! `docs/internals/layout-and-style-invalidation.md`, "Memory per node".

use std::cell::{Cell, OnceCell, RefCell};

use peniko::Brush;

use super::{InputLineMetrics, Node, RawNodeId};

/// The shaping caches of a form control (see the module docs). Each one is
/// keyed by a hash of what it was computed from, so a stale entry is a miss,
/// never a wrong answer.
#[derive(Default)]
pub(crate) struct FormCaches {
    /// A closed `<select>`'s widest option label width in CSS px, with the
    /// hash of what it was shaped from (the labels and the font) — so a
    /// restyle that moves neither re-shapes nothing (#1098). `None` until an
    /// auto-width select is first sized.
    pub(crate) select_label_width: Cell<Option<(u64, f32)>>,
    /// A text-entry control's primary-font metrics, per em, with the hash of
    /// the font properties they were read under — so a restyle that moves no
    /// font property shapes nothing to size the control (#1177). `None` until
    /// the control is first sized.
    pub(crate) form_char_metrics: Cell<Option<(u64, crate::form_control::CharMetrics)>>,
    /// A `submit`/`reset`/`button` `<input>`'s shaped label width, or a
    /// date/time-family/`file` `<input>`'s shaped representative-string
    /// width, with the hash of the label text and font properties it was
    /// shaped under (#1195, review of #1302) — so a restyle that moves
    /// neither shapes nothing. `None` until the control is first sized.
    pub(crate) form_label_width: Cell<Option<(u64, f32)>>,
    /// A text control's displayed text, `(caret x, caret y, full width,
    /// height)`, under the hash of what it was shaped from
    /// (`form_control::displayed_metrics`): a focused single-line `<input>`'s
    /// line for its horizontal scroll (#1721), a `<textarea>`'s text for its
    /// caret reveal and its scroll extent (#827).
    pub(crate) input_line_metrics: Cell<Option<(u64, InputLineMetrics)>>,
    /// A **focused** text control's displayed text as shaped for
    /// [`Self::input_line_metrics`], under the hash of everything it is
    /// shaped from except the caret, so a caret move reads its new position
    /// off this layout instead of shaping the whole text again (review of
    /// #2023: ten arrows in a 15 KB textarea shaped it ten times). Dropped
    /// when the control is shaped unfocused, so only the field being edited
    /// keeps one.
    pub(crate) input_text_layout: RefCell<Option<(u64, parley::layout::Layout<Brush>)>>,
}

/// Layout state only a few boxes hold (see the module docs). Every field's
/// default is "this node has none", and a node whose fields are all default
/// holds no box at all.
#[derive(Default, PartialEq)]
pub(crate) struct RareLayout {
    /// On an **out-of-flow box**: the inline formatting context root whose
    /// lines hold its static position, and the index of its note among
    /// theirs (`InlineLayout::out_of_flow`), as of the last time those lines
    /// were built with the box among their content (#632). A hint, checked
    /// where it is read (`out_of_flow::static_location`): the root must
    /// still hold this box's note there. The index is what keeps a look at
    /// one box from walking the notes of every other box in its paragraph.
    pub(crate) static_ifc_root: Option<(RawNodeId, usize)>,
    /// On an **anonymous block box**: the out-of-flow boxes that sit inside
    /// its run, each with the index of the member it comes right before (0
    /// for one before the first, `run_members.len()` for one after the
    /// last). An out-of-flow box joins no run (#406), so the run's own list
    /// does not say where it was; its static position needs that (#632). A
    /// box before the first member is here too: Taffy's sibling order puts
    /// it at the run's top, but an inline-level one starts the first *line*,
    /// wherever `text-align` puts that. One with an in-flow block between it
    /// and the run is not: it belongs to no line.
    pub(crate) run_out_of_flow: Vec<(usize, RawNodeId)>,
    /// On an `<li>` whose outside marker found no line box to sit on (an
    /// empty item, one holding only a picture or an empty block): the
    /// height of the marker's own line, which the item's content box is
    /// then at least as tall as (Chrome 156: `<li></li>` is one line high,
    /// `<li><div style="height:30px">` stays 30). Applied as a minimum height
    /// by `taffy_style_from_computed`; `None` on every other node.
    pub(crate) marker_line_floor: Option<f32>,
    /// The lines a `-webkit-line-clamp` on an ancestor leaves this IFC root
    /// (#2581): it holds the clamp's last line, which is its line `.0`, and
    /// `.1` says whether anything follows that line in the clamp (so the
    /// line ends in "…" even when it is this root's last). Set by
    /// `RinchDocument::resolve_block_line_clamps`; `None` on every other
    /// node.
    pub(crate) clamp_lines: Option<(usize, bool)>,
    /// The border-box and content-box heights a `-webkit-line-clamp` gives a
    /// box on the way from the clamp to its last line (#2581): the box ends
    /// right after the line, or after the box holding it, whatever follows
    /// it. Applied as the Taffy height by `taffy_style_from_computed`; set
    /// by `RinchDocument::resolve_block_line_clamps`; `None` on every other
    /// node.
    pub(crate) clamp_height: Option<(f32, f32)>,
}

/// The `RareLayout` of a node that has none.
static NO_RARE_LAYOUT: RareLayout = RareLayout {
    static_ifc_root: None,
    run_out_of_flow: Vec::new(),
    marker_line_floor: None,
    clamp_lines: None,
    clamp_height: None,
};

impl Node {
    /// This control's shaping caches, or `None` if nothing was cached on it.
    pub(crate) fn form_caches(&self) -> Option<&FormCaches> {
        self.form_caches.get().map(|b| &**b)
    }

    /// This control's shaping caches, allocated empty on first use.
    pub(crate) fn form_caches_or_init(&self) -> &FormCaches {
        self.form_caches.get_or_init(Box::default)
    }

    /// This node's rare layout state; every field default if it has none.
    pub(crate) fn rare_layout(&self) -> &RareLayout {
        self.rare_layout.as_deref().unwrap_or(&NO_RARE_LAYOUT)
    }

    /// Set one field of this node's rare layout state (`field` picks it).
    /// Writing a field's default to a node that holds none allocates
    /// nothing, and the box is dropped once every field is default again.
    pub(crate) fn set_rare_layout<T: PartialEq + Default>(
        &mut self,
        field: fn(&mut RareLayout) -> &mut T,
        value: T,
    ) {
        if self.rare_layout.is_none() && value == T::default() {
            return;
        }
        let rare = self.rare_layout.get_or_insert_with(Box::default);
        *field(rare) = value;
        if **rare == NO_RARE_LAYOUT {
            self.rare_layout = None;
        }
    }
}

/// Field type of `Node::form_caches`.
pub(crate) type FormCachesSlot = OnceCell<Box<FormCaches>>;

#[cfg(test)]
mod tests {
    use super::*;
    use style::shared_lock::SharedRwLock;

    /// Memory per node: every element, text node and comment is one `Node`
    /// in the node slab, so a byte here is paid tens of thousands of times
    /// in a long document (`docs/internals/layout-and-style-invalidation.md`,
    /// "Memory per node"). In a debug build it was 3,160 bytes before the
    /// cold state moved out of line and 2,456 after (a release build is 8
    /// bytes smaller), and 816 since `computed_style` became a pointer to a
    /// style shared between nodes (`SharedComputedStyle`, 8 bytes where the
    /// inline `ComputedStyle` was 1,648). A field that grows it past this
    /// bound belongs in [`FormCaches`], [`RareLayout`] or a box of its own
    /// unless most nodes use it.
    #[test]
    #[cfg(target_pointer_width = "64")]
    fn node_stays_small() {
        let size = std::mem::size_of::<Node>();
        assert!(size <= 840, "size_of::<Node>() grew to {size} bytes");
        assert_eq!(
            std::mem::size_of_val(&Node::text(1, "", SharedRwLock::new()).computed_style),
            std::mem::size_of::<usize>(),
            "computed_style is one pointer"
        );
    }

    #[test]
    fn cold_slots_are_one_pointer_wide() {
        let word = std::mem::size_of::<usize>();
        assert_eq!(std::mem::size_of::<FormCachesSlot>(), word);
        assert_eq!(std::mem::size_of::<Option<Box<RareLayout>>>(), word);
    }

    #[test]
    fn form_caches_are_allocated_on_first_write_only() {
        let node = Node::element(1, "input", SharedRwLock::new());
        assert!(node.form_caches().is_none());
        node.form_caches_or_init()
            .form_label_width
            .set(Some((7, 12.0)));
        let caches = node.form_caches().expect("allocated by the write");
        assert_eq!(caches.form_label_width.get(), Some((7, 12.0)));
    }

    #[test]
    fn rare_layout_allocates_only_for_a_value_and_drops_when_default() {
        let mut node = Node::element(1, "li", SharedRwLock::new());
        node.set_rare_layout(|r| &mut r.clamp_lines, None);
        assert!(
            node.rare_layout.is_none(),
            "a default write allocates nothing"
        );

        node.set_rare_layout(|r| &mut r.clamp_lines, Some((2, true)));
        node.set_rare_layout(|r| &mut r.marker_line_floor, Some(18.0));
        assert_eq!(node.rare_layout().clamp_lines, Some((2, true)));
        assert_eq!(node.rare_layout().marker_line_floor, Some(18.0));

        node.set_rare_layout(|r| &mut r.clamp_lines, None);
        assert!(node.rare_layout.is_some(), "the floor still needs the box");
        node.set_rare_layout(|r| &mut r.marker_line_floor, None);
        assert!(node.rare_layout.is_none(), "all default again: box dropped");
        assert_eq!(node.rare_layout().clamp_lines, None);
    }
}
