//! [`ValueBuf`], the buffer a reactive `rsx!` binding formats its value into
//! (issue #3275).
//!
//! `rsx!` turns `attr: {|| expr}`, a reactive text child, a `style:` or
//! `class:` binding and a style shorthand (`w: {|| …}`) into an effect that
//! renders the closure's value as a string and writes it to one node. That
//! string used to be `ToString::to_string(&value)`: a fresh heap `String` on
//! every run, dropped at the end of it, whatever the closure returned — a
//! `&'static str`, a `String` the app already owned, or a `Display` type that
//! formats straight from a signal.
//!
//! The effect now owns a `ValueBuf` and formats into it: cleared, not freed,
//! so once it has grown to the longest value the binding has rendered, a run
//! allocates nothing of its own. The text is exactly what `to_string` gave
//! (`Display` with the default formatter, which is what `ToString` calls).
//!
//! The buffer does **not** skip a write whose text is unchanged: the backends
//! already make an identical write a no-op against what the node *holds*
//! (`RinchDocument::set_attribute`, `set_text_content`), and a skip against
//! what the binding last wrote would stop re-asserting a value that something
//! else changed in between.

use std::fmt::{self, Display};

/// A reusable string buffer for a reactive binding's rendered value (see the
/// module docs). Used by `rsx!`-generated code; not meant to be named by apps.
#[doc(hidden)]
#[derive(Debug, Default)]
pub struct ValueBuf(String);

impl ValueBuf {
    /// An empty buffer; it allocates on its first non-empty value.
    pub const fn new() -> Self {
        Self(String::new())
    }

    /// Render `value` with `Display` into the buffer, replacing what it held,
    /// and return the text: the same text `value.to_string()` returns.
    ///
    /// # Panics
    ///
    /// If `value`'s `Display` implementation returns an error, as
    /// `ToString::to_string` does.
    pub fn format<T: Display + ?Sized>(&mut self, value: &T) -> &str {
        self.0.clear();
        fmt::Write::write_fmt(&mut self.0, format_args!("{value}"))
            .expect("a Display implementation returned an error unexpectedly");
        &self.0
    }

    /// [`Self::format`], then resolve a spacing-scale keyword the way
    /// [`crate::resolve_spacing`] does (`"md"` → `var(--rinch-spacing-md)`),
    /// in place: what a reactive style shorthand (`p: {|| …}`) writes.
    pub fn format_spacing<T: Display + ?Sized>(&mut self, value: &T) -> &str {
        self.format(value);
        if let Some(var) = crate::spacing_var(&self.0) {
            self.0.clear();
            self.0.push_str(var);
        }
        &self.0
    }

    /// The text the buffer holds: the last value formatted into it.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Wave(u32);
    impl Display for Wave {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            for x in 0..4 {
                write!(f, "{x},{} ", self.0 + x)?;
            }
            Ok(())
        }
    }

    #[test]
    fn format_matches_to_string() {
        let mut b = ValueBuf::new();
        assert_eq!(b.format(&Wave(3)), Wave(3).to_string());
        assert_eq!(b.format("short"), "short");
        assert_eq!(b.format(&String::from("owned")), "owned");
        assert_eq!(b.format(&1.5_f32), 1.5_f32.to_string());
        assert_eq!(b.format(&true), "true");
        assert_eq!(b.as_str(), "true", "the last value is what it holds");
        assert_eq!(b.format(""), "", "an empty value replaces a longer one");
    }

    #[test]
    fn the_buffer_keeps_its_room() {
        let mut b = ValueBuf::new();
        b.format(&Wave(10));
        let (ptr, cap) = (b.0.as_ptr(), b.0.capacity());
        b.format(&Wave(11));
        b.format("x");
        b.format(&Wave(12));
        assert_eq!(
            (b.0.as_ptr(), b.0.capacity()),
            (ptr, cap),
            "no reallocation"
        );
    }

    #[test]
    fn format_spacing_matches_resolve_spacing() {
        let mut b = ValueBuf::new();
        for v in ["xs", "sm", "md", "lg", "xl", "12px", "", "mdx", "auto"] {
            assert_eq!(b.format_spacing(v), crate::resolve_spacing(v), "{v:?}");
        }
    }
}
