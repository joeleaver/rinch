//! What a node holds besides its tree links: its Stylo data ([`StyloData`]),
//! its dirty bits ([`DirtyFlags`]), its kind and the element or text payload
//! ([`NodeKind`], [`ElementData`], [`TextData`]) and its layout
//! ([`LayoutResult`]). The context Taffy measures it with is in
//! `taffy_context`.

use std::sync::atomic::AtomicBool;

use super::invalidate_sibling_marks;
use bitflags::bitflags;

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

impl TextData {
    /// Replace the text with `text`, in the buffer the node already has
    /// when it is large enough and not far larger (#3527): a value that
    /// changes every frame (a clock, a meter's reading) costs no allocation,
    /// and a text that shrinks a long way gives its room back.
    pub fn set_content(&mut self, text: &str) {
        if self.content.capacity() > 2 * text.len().max(32) {
            self.content = text.to_owned();
        } else {
            self.content.clear();
            self.content.push_str(text);
        }
    }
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
