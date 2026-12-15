//! [`AttrValue`], one attribute's value: shared through an atom while it is
//! the value the element was built with, owned once it starts changing.
//!
//! Interning every value shares the many that repeat (the same `class` on
//! every row, an icon's path data on every instance), but it makes each
//! **changed** value of more than seven bytes cost a trip through
//! string_cache's process-wide set: a lock, a hash, a new entry allocated for
//! a value no element held before, and the old entry freed with its last
//! user. A reactive attribute changing every frame (a live chart's `points`,
//! a `data-*` carrying a position, a `title` with a count in it) paid that on
//! each write (#3389).
//!
//! So the first value an attribute gets is interned, as before, and so is any
//! replacing value of up to seven bytes, which string_cache stores inside the
//! atom without touching the set. A longer replacing value moves the
//! attribute to a `String` of its own, which every later change overwrites
//! in place: no allocation once it has room. An attribute written once never
//! leaves the atom, so the sharing of the values a document is built with is
//! unchanged; what it costs is the enum's tag, eight bytes a pair (see the
//! memory numbers in `docs/internals/memory.md`).

use std::fmt;
use std::ops::Deref;

use style::Atom;

/// The longest value string_cache keeps inside the atom itself, so that
/// interning it is free (`string_cache`'s `MAX_INLINE_LEN`).
const INLINE_LEN: usize = 7;

/// An owned value's buffer is given back to the allocator, and the value
/// copied into one sized to it, when it holds more than this many times the
/// value's length (and more than [`KEEP_SLACK`] bytes): one long value in an
/// attribute's history does not keep its buffer for good.
const SHRINK_FACTOR: usize = 4;

/// Slack an owned value's buffer may always keep, whatever its length.
const KEEP_SLACK: usize = 256;

/// One attribute's value (see the module docs). Compares and reads as
/// its text, whichever way it is held.
pub(super) enum AttrValue {
    /// Interned: the value the attribute was created with, or a short one.
    Shared(Atom),
    /// The attribute's own buffer, overwritten by each later long write.
    /// Boxed so the variant is one word: a bare `String` would make every
    /// attribute pair 32 bytes rather than 24, interned or not.
    #[allow(
        clippy::box_collection,
        reason = "one word, so every pair stays 24 bytes (#3389)"
    )]
    Owned(Box<String>),
}

impl AttrValue {
    /// A new attribute's value: interned, so elements built with the same
    /// value share one copy.
    pub(super) fn new(value: &str) -> Self {
        AttrValue::Shared(Atom::from(value))
    }

    /// Replace the value with `value` (which differs from it).
    pub(super) fn replace(&mut self, value: &str) {
        if value.len() <= INLINE_LEN {
            *self = AttrValue::Shared(Atom::from(value));
            return;
        }
        match self {
            AttrValue::Owned(own)
                if own.capacity() <= (SHRINK_FACTOR * value.len()).max(KEEP_SLACK) =>
            {
                own.clear();
                own.push_str(value);
            }
            _ => *self = AttrValue::Owned(Box::new(value.to_owned())),
        }
    }
}

impl Deref for AttrValue {
    type Target = str;

    #[inline]
    fn deref(&self) -> &str {
        match self {
            AttrValue::Shared(atom) => atom,
            AttrValue::Owned(own) => own,
        }
    }
}

impl Clone for AttrValue {
    /// A copy is a new element's value that nothing has changed yet, so it
    /// is interned like any other first value.
    fn clone(&self) -> Self {
        match self {
            AttrValue::Shared(atom) => AttrValue::Shared(atom.clone()),
            AttrValue::Owned(own) => AttrValue::new(own),
        }
    }
}

impl PartialEq for AttrValue {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

impl Eq for AttrValue {}

impl fmt::Debug for AttrValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&**self, f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_owned(v: &AttrValue) -> bool {
        matches!(v, AttrValue::Owned(_))
    }

    #[test]
    fn a_first_value_is_interned_and_shared() {
        let path = "M3.5 5.5l1.5 1.5l2.5 -2.5M11 6l9 0";
        let (a, b) = (AttrValue::new(path), AttrValue::new(path));
        assert!(!is_owned(&a));
        assert_eq!(a.as_ptr(), b.as_ptr(), "one copy of a repeated value");
    }

    #[test]
    fn a_changing_long_value_is_owned_and_overwritten_in_place() {
        let mut v = AttrValue::new("M0 0 L1 1 Z");
        v.replace("M0 0 L2 2 Z");
        assert!(is_owned(&v), "a long replacing value moves to a buffer");
        let buffer = v.as_ptr();
        v.replace("M0 0 L3 3 Z");
        assert_eq!(&*v, "M0 0 L3 3 Z");
        assert_eq!(v.as_ptr(), buffer, "the next change reuses the buffer");
    }

    #[test]
    fn a_short_replacing_value_goes_back_inside_the_atom() {
        let mut v = AttrValue::new("M0 0 L1 1 Z");
        v.replace("M0 0 L2 2 Z");
        v.replace("none");
        assert!(!is_owned(&v), "seven bytes or fewer need no buffer");
        assert_eq!(&*v, "none");
    }

    #[test]
    fn an_oversized_buffer_is_given_back() {
        let mut v = AttrValue::new("start value");
        v.replace(&"x".repeat(10_000));
        let big = v.as_ptr();
        v.replace("a short-ish value");
        assert_eq!(&*v, "a short-ish value");
        let AttrValue::Owned(own) = &v else {
            panic!("still owned")
        };
        assert!(own.capacity() < 10_000, "the 10 kB buffer was kept");
        assert_ne!(v.as_ptr(), big);
    }

    #[test]
    fn values_compare_as_text_and_a_copy_is_interned() {
        let mut owned = AttrValue::new("row selected");
        owned.replace("row unselected");
        let shared = AttrValue::new("row unselected");
        assert_eq!(owned, shared, "equal text, held two ways");
        let copy = owned.clone();
        assert!(!is_owned(&copy));
        assert_eq!(copy.as_ptr(), shared.as_ptr(), "the copy shares the atom");
    }
}
