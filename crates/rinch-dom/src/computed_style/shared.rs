//! A [`ComputedStyle`] shared between nodes, copy-on-write.
//!
//! A `ComputedStyle` is about 1.6 KB, and most nodes of a document compute the
//! same one as some other node: every text node holds the initial style
//! (styles are read from its parent), and the paragraphs of a long page, the
//! items of a list or the cells of a table compute one style between them. So
//! [`Node::computed_style`](crate::node::Node::computed_style) holds a
//! [`SharedComputedStyle`], a reference-counted pointer that nodes with equal
//! styles share (the style pass finds them, see
//! `style_resolution::style_sharing`).
//!
//! Reading goes through `Deref` (`node.computed_style.display` reads as
//! before). Writing goes through [`SharedComputedStyle::make_mut`], which
//! copies the style first when another node shares it, so a write to one node
//! never reaches another (`Rc::make_mut`). Assigning a whole new style is
//! `node.computed_style = style.into()`.
//!
//! The pointer is an [`Rc`]: a `ComputedStyle` is neither `Send` nor `Sync`
//! (Taffy's `calc()` lengths are raw pointers), so a node never leaves the
//! thread that styles it, and rinch's style pass runs on that thread (it does
//! not use Stylo's parallel traversal). Its reference count moves only when a
//! style is assigned or copied, never on a read.

use std::ops::Deref;
use std::rc::Rc;

use serde::Serialize;

use super::ComputedStyle;

/// A node's computed style, shared with every other node whose style is
/// equal, and copied on write. How sharing works is in the documentation of
/// `computed_style/shared.rs`.
#[derive(Clone)]
pub struct SharedComputedStyle(Rc<ComputedStyle>);

thread_local! {
    /// The initial style, which every node is created with and every text
    /// node keeps: one allocation per thread that builds documents.
    static INITIAL: SharedComputedStyle =
        SharedComputedStyle(Rc::new(ComputedStyle::default()));
}

impl SharedComputedStyle {
    /// A style shared with no other node yet.
    pub fn new(style: ComputedStyle) -> Self {
        Self(Rc::new(style))
    }

    /// The style, to change in place. When another node shares it, this node
    /// gets its own copy first, so the change stays on this node.
    pub fn make_mut(&mut self) -> &mut ComputedStyle {
        Rc::make_mut(&mut self.0)
    }

    /// Whether `a` and `b` are one shared allocation. Pointer identity implies
    /// equal styles; different allocations may still hold equal ones, so this
    /// is a fast path for a value comparison, never a replacement for one.
    pub fn ptr_eq(a: &Self, b: &Self) -> bool {
        Rc::ptr_eq(&a.0, &b.0)
    }

    /// How many nodes (and in-flight copies) share this allocation.
    pub fn share_count(this: &Self) -> usize {
        Rc::strong_count(&this.0)
    }

    /// The allocation's address, an identity for grouping styles; never
    /// dereferenced.
    pub(crate) fn addr(this: &Self) -> usize {
        Rc::as_ptr(&this.0) as usize
    }
}

impl Default for SharedComputedStyle {
    /// The initial style, shared by every node that has not been styled.
    fn default() -> Self {
        INITIAL.with(Clone::clone)
    }
}

impl Deref for SharedComputedStyle {
    type Target = ComputedStyle;

    fn deref(&self) -> &ComputedStyle {
        &self.0
    }
}

impl AsRef<ComputedStyle> for SharedComputedStyle {
    fn as_ref(&self) -> &ComputedStyle {
        &self.0
    }
}

impl From<ComputedStyle> for SharedComputedStyle {
    fn from(style: ComputedStyle) -> Self {
        Self::new(style)
    }
}

impl PartialEq for SharedComputedStyle {
    /// Equal styles, shared or not (one allocation is equal without reading
    /// it).
    fn eq(&self, other: &Self) -> bool {
        Self::ptr_eq(self, other) || *self.0 == *other.0
    }
}

impl PartialEq<ComputedStyle> for SharedComputedStyle {
    fn eq(&self, other: &ComputedStyle) -> bool {
        *self.0 == *other
    }
}

impl std::fmt::Debug for SharedComputedStyle {
    /// As the style itself: sharing is not part of the value.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl Serialize for SharedComputedStyle {
    /// As the style itself.
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::computed_style::DisplayValue;

    #[test]
    fn unstyled_nodes_share_the_initial_style() {
        let a = SharedComputedStyle::default();
        let b = SharedComputedStyle::default();
        assert!(SharedComputedStyle::ptr_eq(&a, &b));
        assert_eq!(*a, ComputedStyle::default());
    }

    #[test]
    fn a_write_to_a_shared_style_copies_it_first() {
        let a = SharedComputedStyle::new(ComputedStyle::default());
        let mut b = a.clone();
        assert!(SharedComputedStyle::ptr_eq(&a, &b));
        assert_eq!(a.display, b.display);
        let other = if a.display == DisplayValue::None {
            DisplayValue::Block
        } else {
            DisplayValue::None
        };
        b.make_mut().display = other;
        assert!(!SharedComputedStyle::ptr_eq(&a, &b));
        assert_ne!(a.display, other, "the write reached the other holder");
        assert_eq!(b.display, other);
    }

    #[test]
    fn a_write_to_an_unshared_style_stays_in_place() {
        let mut a = SharedComputedStyle::new(ComputedStyle::default());
        let before = SharedComputedStyle::addr(&a);
        a.make_mut().opacity = 0.5;
        assert_eq!(SharedComputedStyle::addr(&a), before);
        assert_eq!(a.opacity, 0.5);
    }

    #[test]
    fn equality_is_by_value() {
        let a = SharedComputedStyle::new(ComputedStyle::default());
        let mut b = SharedComputedStyle::new(ComputedStyle::default());
        assert!(!SharedComputedStyle::ptr_eq(&a, &b));
        assert_eq!(a, b);
        b.make_mut().opacity = 0.25;
        assert_ne!(a, b);
    }
}
