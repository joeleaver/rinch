//! Per-site copies of a `for` item's places (issue #3127). Generated code only.
//!
//! A `for` view runs once per item, and every `move` closure it builds (a
//! reactive attribute's effect, a `move` handler, a nested `if`'s branch, …)
//! captures the *places* of the item it names. Two of them naming the same
//! place both move it, which compiles only when the captured place is `Copy`:
//! a `Copy` field, or a reference the field is read through. The macro cannot
//! see types, so it cannot tell `chip.name` (a `String`: E0382) from `row.hits`
//! where `row: &'static Counter` (the closure captured `row`, and must keep
//! reading the one `Cell` through it).
//!
//! So the type system decides. At the top of the view body, where every item
//! binding is whole, the macro emits for each such place a [`start`], one
//! [`leaf`] step, one [`prefix`] step for each proper prefix of the place's
//! path (shortest first) and a [`Finish::finish`]:
//!
//! ```ignore
//! let __rinch_item0_0 = {
//!     use rinch::core::for_item_place::{PickCopy as _, PickOther as _};
//!     let __s = rinch::core::for_item_place::start(&chip, |__p| &__p.inner.hits);
//!     let __s = (&&rinch::core::for_item_place::leaf(__s)).pick();
//!     let __s = (&&rinch::core::for_item_place::prefix(__s, |__p| __p, |__v| &__v.inner.hits)).pick();
//!     let __s = (&&rinch::core::for_item_place::prefix(__s, |__p| &__p.inner, |__v| &__v.hits)).pick();
//!     rinch::core::for_item_place::Finish::finish(__s)
//! };
//! ```
//!
//! Each step is resolved by method lookup on concrete types ("autoref
//! specialization"): the [`PickCopy`] impl, one reference deeper, applies only
//! when its `Copy` bound holds, else the [`PickOther`] impl passes the search
//! on. The result is the first of:
//!
//! - [`Copied`]: the place itself is `Copy` — a copy of it.
//! - [`Through`]: a proper prefix is `Copy` (the shortest one) — a copy of that
//!   prefix, and the rest of the path is read through it on every access, so a
//!   field behind a `&'static` reference is still read through the reference.
//! - [`Owned`]: nothing on the path is `Copy` — a clone of the place. Two sites
//!   naming such a place never compiled, so nothing that compiled before takes
//!   this branch.
//!
//! Every site that reads the place takes its own `Clone::clone` of the result
//! (a copy for the first two) and reads `*` of it where it read the place.
//!
//! The three are `Deref` to the place's type; [`Copied`] and [`Owned`] are
//! `DerefMut` too. [`Through`] is not: the rest of its path passes a `Copy`
//! pointer, and writing through a shared reference never compiled.

use core::marker::PhantomData;
use core::ops::{Deref, DerefMut};

/// No `Copy` place found yet.
#[derive(Clone, Copy)]
pub struct NotFound;

/// The search for one place: the item binding, the path to the place, and what
/// has been found so far.
pub struct Search<'a, T, L, F, W> {
    root: &'a T,
    leaf: F,
    found: W,
    _leaf: PhantomData<fn() -> L>,
}

impl<T, L, F: Copy, W: Copy> Clone for Search<'_, T, L, F, W> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T, L, F: Copy, W: Copy> Copy for Search<'_, T, L, F, W> {}

/// Start the search for the place `leaf` reads from `root`.
#[doc(hidden)]
#[inline(always)]
pub fn start<'a, T, L, F>(root: &'a T, leaf: F) -> Search<'a, T, L, F, NotFound>
where
    F: Fn(&T) -> &L + Copy,
{
    Search {
        root,
        leaf,
        found: NotFound,
        _leaf: PhantomData,
    }
}

/// The step asking whether the place itself is `Copy`.
pub struct LeafCheck<S>(S);

/// Wrap `search` for its leaf step.
#[doc(hidden)]
#[inline(always)]
pub fn leaf<S>(search: S) -> LeafCheck<S> {
    LeafCheck(search)
}

/// The step asking whether the prefix `prefix` reads from the item is `Copy`;
/// `rest` reads the place from that prefix.
pub struct PrefixCheck<S, P, R, Pk> {
    search: S,
    prefix: P,
    rest: R,
    _prefix: PhantomData<fn() -> Pk>,
}

/// Wrap `search` for the step of one prefix.
#[doc(hidden)]
#[inline(always)]
pub fn prefix<'a, T, L, F, W, Pk, P, R>(
    search: Search<'a, T, L, F, W>,
    prefix: P,
    rest: R,
) -> PrefixCheck<Search<'a, T, L, F, W>, P, R, Pk>
where
    P: Fn(&T) -> &Pk,
    R: Fn(&Pk) -> &L,
{
    PrefixCheck {
        search,
        prefix,
        rest,
        _prefix: PhantomData,
    }
}

/// The step that applies when its `Copy` bound holds (or a place was already
/// found). Implemented one reference deeper than [`PickOther`], so method
/// lookup tries it first.
pub trait PickCopy {
    /// The search after this step.
    type Out;
    /// Take this step.
    fn pick(&self) -> Self::Out;
}

/// The step that passes the search on unchanged.
pub trait PickOther {
    /// The search after this step.
    type Out;
    /// Take this step.
    fn pick(&self) -> Self::Out;
}

/// A place found: [`Copied`] or [`Through`].
pub trait Found {}

impl<'a, T, L: Copy, F: Fn(&T) -> &L + Copy> PickCopy
    for &LeafCheck<Search<'a, T, L, F, NotFound>>
{
    type Out = Search<'a, T, L, F, Copied<L>>;
    #[inline(always)]
    fn pick(&self) -> Self::Out {
        let s = self.0;
        Search {
            root: s.root,
            leaf: s.leaf,
            found: Copied(*(s.leaf)(s.root)),
            _leaf: PhantomData,
        }
    }
}

impl<S: Copy> PickOther for LeafCheck<S> {
    type Out = S;
    #[inline(always)]
    fn pick(&self) -> S {
        self.0
    }
}

impl<'a, T, L, F, Pk, P, R> PickCopy for &PrefixCheck<Search<'a, T, L, F, NotFound>, P, R, Pk>
where
    F: Copy,
    Pk: Copy,
    P: Fn(&T) -> &Pk + Copy,
    R: Fn(&Pk) -> &L + Copy,
{
    type Out = Search<'a, T, L, F, Through<Pk, L, R>>;
    #[inline(always)]
    fn pick(&self) -> Self::Out {
        let s = self.search;
        Search {
            root: s.root,
            leaf: s.leaf,
            found: Through {
                prefix: *(self.prefix)(s.root),
                rest: self.rest,
                _leaf: PhantomData,
            },
            _leaf: PhantomData,
        }
    }
}

impl<'a, T, L, F: Copy, W: Found + Copy, Pk, P, R> PickCopy
    for &PrefixCheck<Search<'a, T, L, F, W>, P, R, Pk>
{
    type Out = Search<'a, T, L, F, W>;
    #[inline(always)]
    fn pick(&self) -> Self::Out {
        self.search
    }
}

impl<S: Copy, Pk, P, R> PickOther for PrefixCheck<S, P, R, Pk> {
    type Out = S;
    #[inline(always)]
    fn pick(&self) -> S {
        self.search
    }
}

/// The end of a search: what was found, or a clone of the place.
pub trait Finish {
    /// [`Copied`], [`Through`] or [`Owned`].
    type Out;
    /// End the search.
    fn finish(self) -> Self::Out;
}

impl<T, L, F> Finish for Search<'_, T, L, F, Copied<L>> {
    type Out = Copied<L>;
    #[inline(always)]
    fn finish(self) -> Copied<L> {
        self.found
    }
}

impl<T, L, F, Pk, R> Finish for Search<'_, T, L, F, Through<Pk, L, R>> {
    type Out = Through<Pk, L, R>;
    #[inline(always)]
    fn finish(self) -> Self::Out {
        self.found
    }
}

impl<T, L: Clone, F: Fn(&T) -> &L> Finish for Search<'_, T, L, F, NotFound> {
    type Out = Owned<L>;
    #[inline(always)]
    fn finish(self) -> Owned<L> {
        Owned(L::clone((self.leaf)(self.root)))
    }
}

/// A copy of a `Copy` place. Cloning it copies it; a custom `Clone` of the
/// place's type is never called.
pub struct Copied<L>(L);

impl<L: Copy> Clone for Copied<L> {
    #[inline(always)]
    fn clone(&self) -> Self {
        *self
    }
}

impl<L: Copy> Copy for Copied<L> {}

impl<L> Found for Copied<L> {}

impl<L> Deref for Copied<L> {
    type Target = L;
    #[inline(always)]
    fn deref(&self) -> &L {
        &self.0
    }
}

impl<L> DerefMut for Copied<L> {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut L {
        &mut self.0
    }
}

/// A copy of the shortest `Copy` prefix of a place, and the path from it to the
/// place, read on every access.
pub struct Through<Pk, L, R> {
    prefix: Pk,
    rest: R,
    _leaf: PhantomData<fn() -> L>,
}

impl<Pk: Copy, L, R: Copy> Clone for Through<Pk, L, R> {
    #[inline(always)]
    fn clone(&self) -> Self {
        *self
    }
}

impl<Pk: Copy, L, R: Copy> Copy for Through<Pk, L, R> {}

impl<Pk, L, R> Found for Through<Pk, L, R> {}

impl<Pk, L, R: Fn(&Pk) -> &L> Deref for Through<Pk, L, R> {
    type Target = L;
    #[inline(always)]
    fn deref(&self) -> &L {
        (self.rest)(&self.prefix)
    }
}

/// A clone of a place nothing on whose path is `Copy`.
pub struct Owned<L>(L);

impl<L: Clone> Clone for Owned<L> {
    #[inline(always)]
    fn clone(&self) -> Self {
        Owned(self.0.clone())
    }
}

impl<L> Deref for Owned<L> {
    type Target = L;
    #[inline(always)]
    fn deref(&self) -> &L {
        &self.0
    }
}

impl<L> DerefMut for Owned<L> {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut L {
        &mut self.0
    }
}

/// The value of a whole item binding's copy, for a site that names the binding
/// itself (possibly inside a format string, where it cannot be rewritten): the
/// site shadows the binding's name with it. A whole binding has no proper
/// prefix, so it is never [`Through`].
pub trait Value {
    /// The binding's type.
    type Out;
    /// The value.
    fn value(self) -> Self::Out;
}

impl<L> Value for Copied<L> {
    type Out = L;
    #[inline(always)]
    fn value(self) -> L {
        self.0
    }
}

impl<L> Value for Owned<L> {
    type Out = L;
    #[inline(always)]
    fn value(self) -> L {
        self.0
    }
}

#[cfg(test)]
#[path = "for_item_place_tests.rs"]
mod tests;
