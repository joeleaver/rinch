//! Read-only text selection state: the selection, its ends and unit, and a
//! link click held until the press is known not to be a selection drag.

use super::*;

/// State for read-only text selection (non-contenteditable), which may run
/// across several IFC roots (`text_selection.rs`).
pub(crate) struct TextSelection {
    /// The IFC root where the selection started (the anchor's root).
    pub(crate) ifc_node_id: u64,
    /// Selection anchor (byte offset in the anchor root's flat text, set on
    /// mousedown).
    pub(crate) anchor_offset: usize,
    /// The IFC root the focus is in (updated on mousemove).
    pub(crate) focus_node: u64,
    /// Selection focus/cursor (byte offset in the focus root's flat text).
    pub(crate) focus_offset: usize,
    /// The roots that carry a part of the highlight now, with the ranges
    /// each carries.
    pub(crate) painted: Vec<(u64, Vec<(usize, usize)>)>,
    /// The document's selectable roots, for this layout
    /// (`text_selection_text::RootsCache`).
    pub(crate) cache: Option<Box<text_selection_text::RootsCache>>,
    /// The hit cache's `shape_generation` the highlight was last written at: a
    /// layout moves it, a scroll does not.
    pub(crate) painted_generation: u64,
    /// Where the press that started it was, and whether the pointer has moved
    /// far enough from there to drag: a double- or triple-click's word or
    /// paragraph is not collapsed by the jitter after the click.
    pub(crate) press: (f32, f32),
    pub(crate) dragged: bool,
    /// Which side of the boxes standing at its offset each end is on: an
    /// offset where an inline-block or a float stands cannot say. Set where
    /// the end is made; the anchor keeps its side when the focus moves.
    pub(crate) anchor_side: EndSide,
    pub(crate) focus_side: EndSide,
    /// The word or paragraph a double or triple click selected: a
    /// Shift+click after it extends by that unit (#2256). `None` for a
    /// selection made by a single press.
    pub(crate) unit: Option<SelectionUnit>,
    /// The window x a Shift+Up / Shift+Down aims at, kept across a run of
    /// them (`text_selection_keys`); any other change drops it.
    pub(crate) goal_x: Option<f32>,
    /// Whether a Select All of the page made it (`text_selection_all`): it is
    /// then made again after each layout. Moving its focus with Shift ends
    /// that and leaves this, so Select All again takes the page again.
    pub(crate) page: bool,
}

/// One end of a read-only selection: a root, a byte offset in its text,
/// and the side of the boxes there it is on.
pub(crate) type SelectionEnd = (u64, usize, EndSide);

/// What a double or triple click selected ([`TextSelection::unit`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SelectionUnit {
    /// A paragraph (a triple click), else a word.
    pub(crate) paragraph: bool,
    pub(crate) start: SelectionEnd,
    pub(crate) end: SelectionEnd,
}

/// Which side of the boxes at its offset a selection end is on (review of
/// #2249, Chrome 156). The copy (`text_selection_copy`) reads it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct EndSide {
    /// After the in-flow atomic inlines (`inline-block`, picture, inline
    /// table) at its offset: a point past such a box hit-tests to after it.
    /// A start after them leaves them out, an end after them takes them.
    pub(crate) after_inline: bool,
    /// Whether the floats and positioned boxes at its offset are in the
    /// selection. A float is on no line, so a press or drag never takes
    /// one: Select All's ends do, and a double click's word running on
    /// into one (#2259).
    pub(crate) takes_floats: bool,
}

/// A press on a link inside selectable text, held for the release: a click
/// on a link follows it, a drag across it selects. Which element it clicks is
/// asked at the release (`click_target.rs`); this is what the press knew.
pub(crate) struct HeldLinkClick {
    pub(crate) text_hit: events::TextHitInfo,
    pub(crate) at: (f32, f32),
    pub(crate) viewport: (f32, f32),
}
