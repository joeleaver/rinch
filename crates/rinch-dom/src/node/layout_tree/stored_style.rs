//! How a box holds its Taffy [`Style`]: shared with every other box of equal
//! style, and not at all for the default style.
//!
//! A `Style` is 592 bytes (about 340 of them the grid's templates, names,
//! areas and placements). Until stage 4 of `docs/design/taffy-own-storage.md`
//! the fork's `TaffyTree` held the styles, and its fix 5b
//! (`docs/internals/memory.md`, "Taffy shares equal styles") made them cheap
//! in the way kept here:
//!
//! - A box whose style is [`Style::DEFAULT`] holds none at all:
//!   [`StoredStyle::get`] lends it the tree's one default (a `static` cannot
//!   hold it: a `Style` is not `Sync`, as a length can point at a calc value).
//!   That is every text node with a box: half the boxes of a page of
//!   paragraphs.
//! - Boxes with equal styles share one allocation. A UI repeats a few styles
//!   over many boxes (every row of a list has the same row, label and icon
//!   styles), so the tree keeps a [`StyleTable`] of the styles its boxes
//!   hold, each once behind an `Rc`, and a box given a style equal to one
//!   already there takes another reference to it. Equal is `Style`'s `==`,
//!   so a plain `f32` field (`flex_grow`, `aspect_ratio`, …) holding `-0.0`
//!   matches one holding `0.0`, and the box may read the other's sign of
//!   zero. The fork's `TaffyTree` shared styles by the same `==` since 5b,
//!   so this keeps the behavior layout had. (Lengths are compared by their
//!   bits, so a `-0.0` length keeps its own entry.)
//!
//! The table holds a reference to every style a box holds and nothing else:
//! a style leaves the table when its last box lets go of it (the box is
//! removed or restyled). So it never outgrows the styles in use, and a style
//! held by one box only is rewritten in place and goes back into the table
//! without allocating, which keeps restyling a box (an animation writes one
//! every frame, an atomic inline's measure pins and restores one) free of
//! allocation.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::rc::Rc;

use taffy::Style;

/// A box's style: shared with every other box of its tree whose style is
/// equal, or absent when it is [`Style::DEFAULT`]. Not `Clone`: a copy would
/// hold a reference the table does not count.
#[derive(Debug, Default)]
pub(crate) struct StoredStyle(Option<Rc<Style>>);

impl StoredStyle {
    /// Hold `style`, shared with an equal one already in `table`; nothing
    /// for the default.
    #[inline]
    pub(crate) fn new(style: Style, table: &mut StyleTable) -> Self {
        Self(table.intern(None, style))
    }

    /// The style, `default` (which must be [`Style::DEFAULT`]) when the box
    /// holds none of its own.
    #[inline(always)]
    pub(crate) fn get<'a>(&'a self, default: &'a Style) -> &'a Style {
        match &self.0 {
            Some(style) => style,
            None => default,
        }
    }

    /// Replace the style. An equal style changes nothing; a style no other
    /// box holds is rewritten in place, so restyling a box does not allocate.
    #[inline]
    pub(crate) fn set(&mut self, style: Style, table: &mut StyleTable) {
        if let Some(current) = &self.0 {
            if **current == style {
                return;
            }
        } else if style == Style::DEFAULT {
            return;
        }
        self.0 = table.intern(self.0.take(), style);
    }

    /// Let go of the style, as the box is removed.
    #[inline]
    pub(crate) fn release(self, table: &mut StyleTable) {
        if let Some(style) = self.0 {
            table.release(style);
        }
    }

    /// Whether the box holds a style of its own (not the shared default).
    #[cfg(test)]
    pub(crate) fn is_held(&self) -> bool {
        self.0.is_some()
    }

    /// Whether two boxes hold the very same allocation.
    #[cfg(test)]
    pub(crate) fn shares_with(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            _ => false,
        }
    }
}

/// The styles of one hash. Nearly always one, held inline; several when
/// styles differ only in fields [`style_hash`] leaves out, or when a style is
/// not equal to itself (a NaN `f32`), which is never matched and so may be
/// held several times.
#[derive(Debug)]
enum Bucket {
    /// The one style of this hash.
    One(Rc<Style>),
    /// Several (never fewer than one: an emptied bucket leaves the map). It
    /// does not go back to [`Bucket::One`] as styles leave, so a style
    /// rewritten in place goes back into the room it left without allocating.
    Many(Vec<Rc<Style>>),
}

impl Bucket {
    /// A style of this bucket equal to `style`.
    fn find(&self, style: &Style) -> Option<&Rc<Style>> {
        match self {
            Bucket::One(held) => (**held == *style).then_some(held),
            Bucket::Many(held) => held.iter().find(|held| ***held == *style),
        }
    }

    /// Add `style`.
    fn push(&mut self, style: Rc<Style>) {
        match self {
            Bucket::One(first) => {
                let first = Rc::clone(first);
                *self = Bucket::Many(Vec::from([first, style]));
            }
            Bucket::Many(held) => held.push(style),
        }
    }

    /// Take out `style` (this very allocation): `None` when it is not here,
    /// else whether the bucket is now empty.
    fn remove(&mut self, style: &Rc<Style>) -> Option<bool> {
        match self {
            Bucket::One(held) => Rc::ptr_eq(held, style).then_some(true),
            Bucket::Many(held) => {
                let at = held.iter().position(|held| Rc::ptr_eq(held, style))?;
                held.swap_remove(at);
                Some(held.is_empty())
            }
        }
    }

    /// How many styles it holds.
    #[cfg(test)]
    fn len(&self) -> usize {
        match self {
            Bucket::One(_) => 1,
            Bucket::Many(held) => held.len(),
        }
    }
}

/// The styles a tree's boxes hold, each once, found by a hash of the style.
///
/// A style is found for sharing by `==` and removed by pointer, which needs
/// neither `Eq` nor a hash of every field. The map's removals and insertions
/// never allocate once it has room (it rehashes in place).
#[derive(Debug, Default)]
pub(crate) struct StyleTable {
    /// Every style a box of the tree holds, by [`style_hash`].
    buckets: HashMap<u64, Bucket, BuildHasherDefault<rustc_hash::FxHasher>>,
}

impl StyleTable {
    /// The styles held (counting each shared one once).
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.buckets.values().map(Bucket::len).sum()
    }

    /// What a box that held `old` (or nothing) holds once its style is
    /// `style`: nothing for the default, else an equal style already in the
    /// table, else `old`'s allocation rewritten when no other box holds it,
    /// else a new one.
    fn intern(&mut self, old: Option<Rc<Style>>, style: Style) -> Option<Rc<Style>> {
        if style == Style::DEFAULT {
            if let Some(old) = old {
                self.release(old);
            }
            return None;
        }
        let hash = style_hash(&style);
        if let Some(equal) = self.buckets.get(&hash).and_then(|b| b.find(&style)) {
            let equal = Rc::clone(equal);
            if let Some(old) = old {
                self.release(old);
            }
            return Some(equal);
        }
        let held = match old {
            // Only this box and the table hold it: take it out of the table
            // and rewrite it.
            Some(mut old) if Rc::strong_count(&old) == 2 && self.remove(&old) => {
                *Rc::get_mut(&mut old).expect("no reference but the box's is left") = style;
                old
            }
            Some(old) => {
                self.release(old);
                Rc::new(style)
            }
            None => Rc::new(style),
        };
        match self.buckets.get_mut(&hash) {
            Some(bucket) => bucket.push(Rc::clone(&held)),
            None => {
                self.buckets.insert(hash, Bucket::One(Rc::clone(&held)));
            }
        }
        Some(held)
    }

    /// A box lets go of `style`: the table forgets it when no other box
    /// holds it.
    fn release(&mut self, style: Rc<Style>) {
        if Rc::strong_count(&style) == 2 {
            self.remove(&style);
        }
    }

    /// Take `style` (this very allocation) out of the table; whether it was
    /// there.
    fn remove(&mut self, style: &Rc<Style>) -> bool {
        let hash = style_hash(style);
        let Some(bucket) = self.buckets.get_mut(&hash) else {
            return false;
        };
        match bucket.remove(style) {
            None => false,
            Some(emptied) => {
                if emptied {
                    self.buckets.remove(&hash);
                }
                true
            }
        }
    }
}

/// A length's bits, from its public parts: its tag and its value. Equal
/// lengths have equal bits (the derived `==` compares the packed form, and
/// rinch builds Taffy without `calc`, so no length holds a pointer).
#[inline]
fn length_bits(length: taffy::CompactLength) -> u64 {
    (length.tag() as u64) ^ (u64::from(length.value().to_bits()) << 32)
}

/// A hash of the fields that most often tell two styles apart. Equal styles
/// hash equal (each field hashed compares by exactly the bits hashed), and
/// styles alike in all of them share a bucket, where `==` tells them apart.
/// Plain `f32` fields are left out: `0.0 == -0.0` with different bits.
fn style_hash(style: &Style) -> u64 {
    use std::hash::Hash;
    let mut h = rustc_hash::FxHasher::default();
    std::mem::discriminant(&style.display).hash(&mut h);
    std::mem::discriminant(&style.position).hash(&mut h);
    std::mem::discriminant(&style.box_sizing).hash(&mut h);
    std::mem::discriminant(&style.float).hash(&mut h);
    std::mem::discriminant(&style.clear).hash(&mut h);
    for d in [style.size.width, style.size.height] {
        h.write_u64(length_bits(d.into_raw()));
    }
    for s in [style.min_size, style.max_size] {
        for l in [s.width, s.height] {
            h.write_u64(length_bits(l.into_raw()));
        }
    }
    for r in [style.inset, style.margin] {
        for l in [r.left, r.right, r.top, r.bottom] {
            h.write_u64(length_bits(l.into_raw()));
        }
    }
    for r in [style.padding, style.border] {
        for l in [r.left, r.right, r.top, r.bottom] {
            h.write_u64(length_bits(l.into_raw()));
        }
    }
    h.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sized(w: f32) -> Style {
        Style {
            size: taffy::Size {
                width: taffy::Dimension::length(w),
                height: taffy::Dimension::auto(),
            },
            ..Style::default()
        }
    }

    #[test]
    fn the_default_style_is_not_held() {
        let mut table = StyleTable::default();
        let s = StoredStyle::new(Style::default(), &mut table);
        assert!(!s.is_held());
        assert_eq!(table.len(), 0);
        let default = Style::DEFAULT;
        assert_eq!(*s.get(&default), Style::DEFAULT);
    }

    #[test]
    fn equal_styles_share_one_allocation_until_the_last_lets_go() {
        let mut table = StyleTable::default();
        let a = StoredStyle::new(sized(10.0), &mut table);
        let b = StoredStyle::new(sized(10.0), &mut table);
        let c = StoredStyle::new(sized(20.0), &mut table);
        assert!(a.shares_with(&b));
        assert!(!a.shares_with(&c));
        assert_eq!(table.len(), 2);
        a.release(&mut table);
        assert_eq!(table.len(), 2, "b still holds the 10px style");
        b.release(&mut table);
        c.release(&mut table);
        assert_eq!(table.len(), 0);
    }

    #[test]
    fn a_style_held_once_is_rewritten_in_place() {
        let mut table = StyleTable::default();
        let mut a = StoredStyle::new(sized(10.0), &mut table);
        let before = Rc::as_ptr(a.0.as_ref().unwrap());
        a.set(sized(11.0), &mut table);
        assert_eq!(Rc::as_ptr(a.0.as_ref().unwrap()), before);
        assert_eq!(table.len(), 1);
        // A shared one is not: the other box keeps it.
        let b = StoredStyle::new(sized(11.0), &mut table);
        a.set(sized(12.0), &mut table);
        assert!(!a.shares_with(&b));
        assert_eq!(*b.get(&Style::DEFAULT), sized(11.0));
        assert_eq!(table.len(), 2);
        a.set(Style::default(), &mut table);
        assert!(!a.is_held());
        assert_eq!(table.len(), 1);
    }

    #[test]
    fn negative_zero_hashes_with_its_own_bits() {
        // `-0.0` and `0.0` lengths are different lengths to `==` (it compares
        // the packed bits), so they need not share; they must not panic or
        // be confused with each other.
        let mut table = StyleTable::default();
        let a = StoredStyle::new(sized(0.0), &mut table);
        let b = StoredStyle::new(sized(-0.0), &mut table);
        assert_eq!(
            a.get(&Style::DEFAULT) == b.get(&Style::DEFAULT),
            a.shares_with(&b)
        );
    }
}
