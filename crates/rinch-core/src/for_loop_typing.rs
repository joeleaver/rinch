//! Signature pins for the closures an rsx `for` loop builds (issue #3126).
//! Generated code only.
//!
//! rustc infers a closure's parameter types from the function it is passed to
//! only when the closure *is* the argument. The rsx `for` loop sometimes has to
//! build its key or view closure inside a block that first shadow-clones what
//! the closure captures (`{ let mut s = Clone::clone(&s); move |item, …| … }`),
//! and a block is type-checked with the call's other plain arguments, before
//! the collection closure has said what the item type is. A view reading
//! `item.0` then fails with E0282.
//!
//! The pins take the collection closure (already type-checked, since the
//! generated code binds it to a local first) and the key or view closure as a
//! direct argument. The item type comes from the collection's return type, so
//! the closure's parameter is known before its body is checked. Each returns
//! its closure unchanged.

use crate::dom::{NodeHandle, RenderScope};

/// The key closure of a `for` loop over what `collection` returns, unchanged.
#[doc(hidden)]
#[inline(always)]
pub fn for_key_of<T, C, K>(_collection: &C, key: K) -> K
where
    C: Fn() -> Vec<T>,
    K: Fn(&T) -> String,
{
    key
}

/// The view closure of a `for` loop over what `collection` returns, unchanged.
#[doc(hidden)]
#[inline(always)]
pub fn for_view_of<T, C, V>(_collection: &C, view: V) -> V
where
    C: Fn() -> Vec<T>,
    V: Fn(T, &mut RenderScope) -> NodeHandle,
{
    view
}
