//! A node's **cold** state: what only a few kinds of node ever hold, kept out
//! of line so every other node does not pay for it.
//!
//! Every [`Node`] lives in one `slab::Slab<Node>`, so each byte of `Node` is
//! paid by every element, text node and comment in the document — tens of
//! thousands of them in a long list or editor document. These groups of
//! fields were large and used by almost no node:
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
//!   to the default. It also holds where an out-of-flow box was hoisted to
//!   (#591) and an absolute box's static anchor (#1404).
//!   It also keeps the one piece of control state that is not a cache, an
//!   `<input>`'s app-written `value` once the user changed it (#3714).
//! * [`MotionSpecs`] — the parsed `transition` and `animation` lists, 48
//!   bytes inline before, on the few nodes that declare one.
//!
//! The node's size, what was moved here and the test that pins it:
//! `docs/internals/layout-and-style-invalidation.md`, "Memory per node".

use std::cell::{Cell, OnceCell, RefCell};

use peniko::Brush;

use super::{InputLineMetrics, Node, RawNodeId};
use crate::animation::types::AnimationSpec;
use crate::out_of_flow::StaticAnchor;
use crate::transition::TransitionSpec;

/// A `field-sizing: content` textarea's text heights, `(width bits, height)`,
/// under the key of what its text is shaped from.
type ContentSizedHeights = Option<(u64, Vec<(u32, f32)>)>;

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
    /// A text control's text as shaped at 1x, its lines' starts, baselines
    /// and boxes (`form_control::FieldLines`), under the hash of what it was
    /// shaped from: where paint puts each device-scale line off scale 1
    /// (#3800). Kept whenever the text is shaped at 1x — by
    /// `displayed_metrics` and by paint at scale 1 — so a repaint at another
    /// scale shapes nothing at 1x (#3801).
    pub(crate) field_lines: RefCell<Option<(u64, std::rc::Rc<crate::form_control::FieldLines>)>>,
    /// A `field-sizing: content` `<textarea>`'s text height at each width
    /// it was measured at, under the hash of what its text is shaped from
    /// (`ContentSizing::key`, #3203), so a layout's repeated measures at one
    /// width shape once. A few widths are kept; a new key drops them all.
    pub(crate) content_sized_heights: RefCell<ContentSizedHeights>,
    /// A `<textarea>`'s **unrounded** content-box width as of its last
    /// layout (`refresh_textarea_extents` writes it): the width its text is
    /// broken at (`form_control::text_column`). A `field-sizing: content`
    /// textarea's measure breaks its text at Taffy's unrounded width, so
    /// paint, the caret and the scroll extent must too, or a line within the
    /// rounding of the column's edge wraps in one and not the other (review
    /// of #3203; #3202 is the same for an inline formatting context). `None`
    /// until laid out, or while the node has no box.
    pub(crate) textarea_content_width: Cell<Option<f32>>,
    /// Not a cache: an `<input>`'s `value` attribute as the app last wrote
    /// it (HTML's default value, `""` for none), kept once the runtime's own
    /// writes (a keystroke, a step) replace the attribute with the live value
    /// (`Node::write_live_value`); `None` while the attribute is the app's.
    /// A number or range input counts its step from it (#3714). Here, not
    /// on `Node`, as only a control the user changed holds one.
    pub(crate) authored_value: Option<Box<str>>,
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
    /// The block container whose **box-tree and Taffy child lists hold this
    /// out-of-flow box**, when that is not its DOM parent (#591).
    ///
    /// `Some(host)` exactly when this node is an out-of-flow box
    /// ([`InlineFlowRole::OutOfFlow`](super::InlineFlowRole::OutOfFlow)) and at least one non-atomic
    /// `display: inline` element stands between it and `host` — the nearest
    /// ancestor that is neither such an inline element nor a `display:
    /// contents` wrapper. Such an inline is detached into its IFC whole, so a
    /// box left in its Taffy child list is laid out by nobody; CSS 2.1 §9.4.2
    /// says the box does not split the inline either, so no anonymous box
    /// takes it. It is therefore made a **unit of the host** — `collect_run_units`
    /// emits it right after the inline element it sits in, `box_tree_children`
    /// of the inline omits it, and [`crate::RinchDocument::box_tree_parent`]
    /// answers the host — which is what gives it the host's Taffy list (its
    /// containing block in CSS, or the ICB through #204), the host's paint
    /// sequence, and the host's `layer_bounds`.
    ///
    /// Recomputed from scratch every `ifc_dirty` pass by
    /// `RinchDocument::recompute_contributes_in_flow_block`, which reports every
    /// box whose value changed; `RinchDocument::rehome_hoisted_out_of_flow` then
    /// rebuilds the Taffy lists of the old and new host — a span restyled to
    /// `inline-block` un-hoists its box, a span restyled back re-hoists it.
    /// An atomic inline (`inline-block`, `inline-flex`, `inline-grid`) resets the walk: a box inside one belongs to it, as the
    /// `DropdownMenu` root's panels do.
    ///
    /// Read through [`Node::hoisted_out_of_flow_to`].
    pub(crate) hoisted_out_of_flow_to: Option<RawNodeId>,
    /// Where this absolute box's **static position** lies on the inline
    /// axis of its containing block, as the last layout found it — start,
    /// centre or end, by how it is aligned (`out_of_flow::StaticAnchor`,
    /// `RinchDocument::resolve_static_shrink_to_fit`, #1404). An auto-width
    /// box with both inline insets `auto` is shrunk to fit in the room that
    /// leaves it, and every bake of its size reads it. `StaticAnchor::EDGE`
    /// (the block's start edge: the whole width) on every other box.
    pub(crate) abs_static_anchor: StaticAnchor,
    /// The same on the vertical axis (rinch #3824): where a box with both
    /// vertical insets `auto` and a `stretch` height, min or max height
    /// starts, ends or is centred, the room that size fills.
    pub(crate) abs_static_anchor_y: StaticAnchor,
}

/// The parsed CSS `transition` and `animation` specs of a node that declares
/// either (see the module docs). Most nodes declare neither and hold no box.
#[derive(Default)]
pub(crate) struct MotionSpecs {
    transitions: Vec<TransitionSpec>,
    animations: Vec<AnimationSpec>,
}

/// The `RareLayout` of a node that has none.
static NO_RARE_LAYOUT: RareLayout = RareLayout {
    static_ifc_root: None,
    run_out_of_flow: Vec::new(),
    marker_line_floor: None,
    clamp_lines: None,
    clamp_height: None,
    hoisted_out_of_flow_to: None,
    abs_static_anchor: StaticAnchor::EDGE,
    abs_static_anchor_y: StaticAnchor::EDGE,
};

impl Node {
    /// This control's shaping caches, or `None` if nothing was cached on it.
    pub(crate) fn form_caches(&self) -> Option<&FormCaches> {
        self.form_caches.get().map(|b| &**b)
    }

    /// The `value` the app wrote, kept aside by a live-value write
    /// ([`FormCaches::authored_value`]); `None` while the attribute is it.
    pub(crate) fn authored_value(&self) -> Option<&str> {
        self.form_caches()?.authored_value.as_deref()
    }

    /// Keep (`Some`) or drop (`None`) the app-written `value`
    /// ([`FormCaches::authored_value`]); dropping allocates nothing.
    pub(crate) fn set_authored_value(&mut self, value: Option<Box<str>>) {
        if value.is_none() && self.form_caches().is_none() {
            return;
        }
        self.form_caches_or_init();
        if let Some(caches) = self.form_caches.get_mut() {
            caches.authored_value = value;
        }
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

    /// The block container whose box-tree and Taffy child lists hold this
    /// out-of-flow box when that is not its DOM parent (#591), or `None`
    /// (the `RareLayout` field of that name says when).
    pub fn hoisted_out_of_flow_to(&self) -> Option<RawNodeId> {
        self.rare_layout().hoisted_out_of_flow_to
    }

    /// This node's parsed CSS transition specs; empty if it declares none.
    pub fn transition_specs(&self) -> &[TransitionSpec] {
        self.motion.as_deref().map_or(&[], |m| &m.transitions)
    }

    /// This node's parsed CSS animation specs; empty if it declares none.
    pub fn animation_specs(&self) -> &[AnimationSpec] {
        self.motion.as_deref().map_or(&[], |m| &m.animations)
    }

    /// Replace this node's transition specs. Allocates the box only for a
    /// non-empty list, and drops it once both lists are empty.
    pub(crate) fn set_transition_specs(&mut self, specs: Vec<TransitionSpec>) {
        self.set_motion(|m| &mut m.transitions, specs);
    }

    /// Replace this node's animation specs, as
    /// [`Self::set_transition_specs`] does its transition specs.
    pub(crate) fn set_animation_specs(&mut self, specs: Vec<AnimationSpec>) {
        self.set_motion(|m| &mut m.animations, specs);
    }

    fn set_motion<T>(&mut self, field: fn(&mut MotionSpecs) -> &mut Vec<T>, specs: Vec<T>) {
        if self.motion.is_none() && specs.is_empty() {
            return;
        }
        let motion = self.motion.get_or_insert_with(Box::default);
        *field(motion) = specs;
        if motion.transitions.is_empty() && motion.animations.is_empty() {
            self.motion = None;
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
    /// inline `ComputedStyle` was 1,648). 784 once attributes became an
    /// interned boxed slice (`Attributes`, 16 bytes where the `HashMap` was
    /// 48), and 696 once the dead `computed_style_str` went, the
    /// `transition`/`animation` specs moved to [`MotionSpecs`] and the
    /// hoisting host and static anchor of out-of-flow boxes to [`RareLayout`];
    /// 680 once the node stopped keeping its box's Taffy id (a node's box is
    /// named by the node's id, `docs/design/taffy-own-storage.md` stage 4).
    /// The pin is that size exactly (672 in a release build, which drops
    /// debug-only fields), so any change is a decision: a field that grows
    /// it belongs in [`FormCaches`], [`RareLayout`], [`MotionSpecs`] or a
    /// box of its own unless most nodes use it, and a change that shrinks
    /// it updates the number here.
    #[test]
    #[cfg(target_pointer_width = "64")]
    fn node_stays_small() {
        let size = std::mem::size_of::<Node>();
        let pinned = if cfg!(debug_assertions) { 680 } else { 672 };
        assert_eq!(
            size, pinned,
            "size_of::<Node>() is {size} bytes, pinned at {pinned}: every node in the slab \
             pays each byte; a growth needs a reason, a shrink updates the pin"
        );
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
        assert_eq!(std::mem::size_of::<Option<Box<MotionSpecs>>>(), word);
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

    #[test]
    fn hoisting_host_and_static_anchor_live_in_rare_layout() {
        let mut node = Node::element(1, "div", SharedRwLock::new());
        assert_eq!(node.hoisted_out_of_flow_to(), None);
        assert_eq!(node.rare_layout().abs_static_anchor, StaticAnchor::EDGE);
        node.set_rare_layout(|r| &mut r.abs_static_anchor, StaticAnchor::EDGE);
        assert!(
            node.rare_layout.is_none(),
            "the default anchor allocates nothing"
        );

        node.set_rare_layout(|r| &mut r.hoisted_out_of_flow_to, Some(7));
        node.set_rare_layout(|r| &mut r.abs_static_anchor, StaticAnchor::End(40.0));
        assert_eq!(node.hoisted_out_of_flow_to(), Some(7));
        assert_eq!(
            node.rare_layout().abs_static_anchor,
            StaticAnchor::End(40.0)
        );

        node.set_rare_layout(|r| &mut r.hoisted_out_of_flow_to, None);
        node.set_rare_layout(|r| &mut r.abs_static_anchor, StaticAnchor::EDGE);
        assert!(node.rare_layout.is_none(), "all default again: box dropped");
    }

    #[test]
    fn motion_specs_allocate_only_for_a_list_and_drop_when_both_empty() {
        let mut node = Node::element(1, "div", SharedRwLock::new());
        node.set_transition_specs(Vec::new());
        assert!(node.motion.is_none(), "an empty list allocates nothing");
        assert!(node.transition_specs().is_empty());
        assert!(node.animation_specs().is_empty());

        node.set_transition_specs(vec![TransitionSpec {
            property: crate::transition::TransitionProperty::Opacity,
            duration_ms: 1000.0,
            delay_ms: 0.0,
            timing: Default::default(),
        }]);
        node.set_animation_specs(vec![AnimationSpec {
            name: "spin".into(),
            duration_ms: 1000.0,
            delay_ms: 0.0,
            timing: Default::default(),
            direction: crate::animation::types::AnimationDirection::Normal,
            iteration_count: crate::animation::types::IterationCount::Infinite,
            fill_mode: crate::animation::types::AnimationFillMode::None,
            play_state: crate::animation::types::AnimationPlayState::Running,
        }]);
        assert_eq!(node.transition_specs().len(), 1);
        assert_eq!(node.animation_specs().len(), 1);

        node.set_transition_specs(Vec::new());
        assert!(node.motion.is_some(), "the animation still needs the box");
        assert_eq!(node.animation_specs().len(), 1);
        node.set_animation_specs(Vec::new());
        assert!(node.motion.is_none(), "both empty again: box dropped");
    }
}
