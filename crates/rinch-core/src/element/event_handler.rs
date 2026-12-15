//! [`IntoEventHandler`]: how `rsx!` turns a component's `on*` prop value into
//! the field's callback type (split out of `element.rs`, issue #3387).

use std::rc::Rc;

use super::{Callback, ValueCallback};

/// Trait for converting event handlers into component field values.
///
/// Used by the RSX macro for `on*` prop assignments. Supports both direct types
/// (e.g., `Callback`) and optional types (e.g., `Option<Callback>`) as field targets,
/// so custom components can use `on_toggle: Callback` while built-in components
/// continue to use `Option<Callback>`.
///
/// # Hook props: `Rc<dyn Fn(..) -> R>`
///
/// A prop whose field is a plain shared function, `Rc<dyn Fn(..) -> R>` (or
/// `Option` of one, or an alias to one such as `MenuKeyHook`), takes a closure
/// or an existing `Rc` of that type (issue #3387). The signatures covered:
///
/// | Arguments | Signature |
/// |---|---|
/// | none | `Fn() -> R` |
/// | one, by reference | `Fn(&A) -> R` (`MenuKeyHook`'s `Fn(&KeyEventData) -> bool`) |
/// | two or three, by value | `Fn(A, B) -> R`, `Fn(A, B, C) -> R` |
///
/// One argument taken **by value** is left out on purpose: `Fn(A) -> R` and
/// `Fn(&A) -> R` impls side by side differ only in the reference's lifetime
/// being higher-ranked, which rustc flags as a future incompatibility
/// (`coherence_leak_check`, rust-lang/rust#56105). A one-value prop that
/// returns nothing is a [`ValueCallback<T>`]; one that answers takes its
/// value by reference.
///
/// A custom component's hook prop should use one of these shapes: a newtype
/// of its own cannot be converted, as the orphan rules forbid a downstream
/// crate's `impl<F: Fn(..)> IntoEventHandler<Its> for F`.
///
/// The closure's arguments need their types written, as in
/// `on_key: move |k: &KeyEventData| k.key == "x"`: the field picks the impl,
/// and Rust does not infer a closure's signature through an impl. A reference
/// argument written with its type is also what makes the closure accept every
/// lifetime, which `dyn Fn(&A)` asks for.
pub trait IntoEventHandler<T> {
    fn into_event_handler(self) -> T;
}

/// Blanket: any `IntoEventHandler<T>` also works for `Option<T>`.
impl<V, T> IntoEventHandler<Option<T>> for V
where
    V: IntoEventHandler<T>,
{
    fn into_event_handler(self) -> Option<T> {
        Some(IntoEventHandler::<T>::into_event_handler(self))
    }
}

// ── Callback impls ──

impl IntoEventHandler<Callback> for Callback {
    fn into_event_handler(self) -> Callback {
        self
    }
}

impl<F: Fn() + 'static> IntoEventHandler<Callback> for F {
    fn into_event_handler(self) -> Callback {
        Callback::from(self)
    }
}

// ── ValueCallback<T> impls ──

impl<T: 'static> IntoEventHandler<ValueCallback<T>> for ValueCallback<T> {
    fn into_event_handler(self) -> ValueCallback<T> {
        self
    }
}

impl<T: 'static, F: Fn(T) + 'static> IntoEventHandler<ValueCallback<T>> for F {
    fn into_event_handler(self) -> ValueCallback<T> {
        ValueCallback::from(self)
    }
}

// ── Rc<dyn Fn(..) -> R> impls (issue #3387) ──

/// For one `dyn Fn` signature: the closure impl, which shares the closure in
/// an `Rc`, and the identity impl for an `Rc` built by hand. The two do not
/// overlap: `Fn` is a fundamental trait, so `Rc<dyn Fn(..)>` is known not to
/// implement it.
macro_rules! rc_fn_handler {
    (
        [$($param:ident $(: ?$unsized:ident)?),*]
        $($sig:tt)*
    ) => {
        impl<R: 'static, $($param: 'static $(+ ?$unsized)?,)* F> IntoEventHandler<Rc<dyn $($sig)*>> for F
        where
            F: $($sig)* + 'static,
        {
            fn into_event_handler(self) -> Rc<dyn $($sig)*> {
                Rc::new(self)
            }
        }

        impl<R: 'static, $($param: 'static $(+ ?$unsized)?,)*> IntoEventHandler<Rc<dyn $($sig)*>>
            for Rc<dyn $($sig)*>
        {
            fn into_event_handler(self) -> Rc<dyn $($sig)*> {
                self
            }
        }
    };
}

rc_fn_handler!([] Fn() -> R);
rc_fn_handler!([A, B] Fn(A, B) -> R);
rc_fn_handler!([A, B, C] Fn(A, B, C) -> R);
rc_fn_handler!([A: ?Sized] Fn(&A) -> R);
