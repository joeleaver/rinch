//! Asking whether a generic type satisfies a bound that its function does not require.

/// Whether a type satisfies a bound, asked in code that is generic over it and does
/// not require the bound: `holds!(F: Fn())`, `holds!(F, T: Fn() -> T)` (the first
/// name is the type asked about, the others are the parameters its bound names).
///
/// How: `Iterator::fuse` promises that an iterator which has answered `None` goes on
/// doing so, and that it adds nothing to one that is a `FusedIterator`. The probe
/// answers `None` and then `Some`, and is a `FusedIterator` only where the bound
/// holds. So a `Some` through `fuse` proves the bound: without it the wrapper would
/// have broken its promise. The other way round nothing is promised: a standard
/// library that no longer looks at `FusedIterator` would make this answer `false`
/// always, which callers must take as "not known". The optimizer makes it a constant.
#[doc(hidden)]
#[macro_export]
macro_rules! __holds {
    ($t:ident $(, $p:ident)* : $($bound:tt)+) => {{
        struct Probe<$t $(, $p)*>(bool, ::std::marker::PhantomData<($t, $($p,)*)>);
        impl<$t $(, $p)*> ::std::iter::Iterator for Probe<$t $(, $p)*> {
            type Item = ();
            fn next(&mut self) -> ::std::option::Option<()> {
                ::std::mem::replace(&mut self.0, true).then_some(())
            }
        }
        impl<$t $(, $p)*> ::std::iter::FusedIterator for Probe<$t $(, $p)*>
        where
            $t: $($bound)+
        {
        }
        let mut probe =
            ::std::iter::Iterator::fuse(Probe::<$t $(, $p)*>(false, ::std::marker::PhantomData));
        ::std::iter::Iterator::next(&mut probe);
        ::std::iter::Iterator::next(&mut probe).is_some()
    }};
}

/// Hands a closure through, so that its kind follows from its own body.
///
/// A closure written straight into a call whose parameter is an `FnMut` gets that kind
/// from the parameter, and is not an [`Fn`] even if it changes nothing it owns. This
/// has no bound for the compiler to take a kind from; a `let` before the call does the
/// same. `rsx!` wraps the effects it makes in it: an app's expression that changes what
/// it captured still compiles, and its effect ends with a panic in it.
#[doc(hidden)]
#[inline(always)]
pub fn own_kind<F>(f: F) -> F {
    f
}

/// [`own_kind`] for rinch's own effects, which must all go on after a panic: one that
/// changes what it owns does not compile. Keep such state in a cell.
#[doc(hidden)]
#[inline(always)]
pub fn runs_again<F: Fn()>(f: F) -> F {
    f
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::panic::RefUnwindSafe;
    use std::rc::Rc;

    fn is_fn<F: FnMut() + 'static>(_: &F) -> bool {
        crate::__holds!(F: Fn())
    }
    fn is_source<T, F: FnMut() -> T>(_: &F) -> bool {
        crate::__holds!(F, T: Fn() -> T)
    }
    fn is_drawer<F: FnMut(&mut [u8], u32)>(_: &F) -> bool {
        crate::__holds!(F: Fn(&mut [u8], u32))
    }
    fn has_no_cell<T>() -> bool {
        crate::__holds!(T: RefUnwindSafe)
    }

    /// Fails with a standard library that stops telling: then every effect of a page
    /// stays ended after a panic in it, and this needs another way to ask.
    #[test]
    fn a_closure_that_changes_nothing_it_owns_is_known() {
        let name = String::from("a");
        let log = Rc::new(RefCell::new(Vec::new()));
        let push = move || log.borrow_mut().push(name.clone());
        assert!(is_fn(&push));
        let one = || 1;
        assert!(is_source(&one));
        let draw = |pixels: &mut [u8], _: u32| pixels[0] = 1;
        assert!(is_drawer(&draw));

        // Written into the call it takes the kind of the parameter.
        assert!(!is_fn(&|| ()));
        assert!(is_fn(&super::own_kind(|| ())));

        let (mut items, mut n) = (vec![2, 1], 0);
        assert!(!is_fn(&move || items.sort()));
        assert!(!is_source(&move || {
            n += 1;
            n
        }));
        let mut last = vec![0];
        assert!(!is_drawer(&move |_, w| last.push(w)));

        assert!(has_no_cell::<Vec<String>>());
        assert!(!has_no_cell::<Vec<Rc<RefCell<String>>>>());
        assert!(!has_no_cell::<Rc<dyn Fn()>>());
    }
}
