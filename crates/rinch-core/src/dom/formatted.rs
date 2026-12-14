//! [`with_formatted`], how a reactive `rsx!` binding renders its value to
//! text (issue #3275).
//!
//! `rsx!` turns `attr: {|| expr}`, a reactive text child, a `style:` or
//! `class:` binding and a style shorthand (`w: {|| …}`) into an effect that
//! renders the closure's value as a string and writes it to one node. That
//! string used to be `ToString::to_string(&value)`: a fresh heap `String` on
//! every run (grown several times on the way for a long value), dropped at the
//! end of it, whatever the closure returned — a `&'static str`, a `String` the
//! app already owned, or a `Display` type that formats straight from a signal.
//!
//! The value is now formatted into **one scratch buffer per thread**, lent to
//! the write and taken back: cleared, not freed, so once it has grown to the
//! longest value written, a run allocates nothing of its own. The text is
//! exactly what `to_string` gave (`Display` with the default formatter, which
//! is what `ToString` calls).
//!
//! Why per thread and not per binding: a buffer kept by each effect would hold
//! a second copy of every binding's text beside the node's own for as long as
//! the binding lives, and as much as the longest value it ever rendered (a
//! 5 MB preview, then an empty one). The scratch is one buffer, bounded by
//! [`SCRATCH_KEEP`]: a longer value is formatted into a buffer of its own and
//! freed after the write, as before.
//!
//! **Re-entrancy.** The buffer is *taken* out of its slot for the length of
//! the format and the write, so a binding that runs while another holds it (a
//! `Display` impl or a write that flushes effects) finds the slot empty and
//! formats into a fresh `String`. Nothing panics and nothing is shared.
//!
//! **No skip.** An unchanged text is still written: the backends already make
//! an identical write a no-op against what the node *holds*
//! (`RinchDocument::set_attribute`, `set_text_content`), and a skip against
//! what the binding last wrote would stop re-asserting a value that something
//! else changed in between.

use std::cell::Cell;
use std::fmt::{self, Display};

/// The most capacity the scratch buffer keeps between writes, in bytes. A
/// value longer than this is formatted into a buffer that is freed after its
/// write, so one huge value does not stay resident.
const SCRATCH_KEEP: usize = 64 * 1024;

thread_local! {
    static SCRATCH: Cell<String> = const { Cell::new(String::new()) };
}

/// Render `value` with `Display` (the text `value.to_string()` returns) and
/// hand it to `write`, without allocating once the thread's scratch buffer has
/// room (see the module docs). Used by `rsx!`-generated code.
///
/// # Panics
///
/// If `value`'s `Display` implementation returns an error, as
/// `ToString::to_string` does.
#[doc(hidden)]
pub fn with_formatted<T: Display + ?Sized, R>(value: &T, write: impl FnOnce(&str) -> R) -> R {
    lend(|buf| {
        format_into(buf, value);
        write(buf)
    })
}

/// [`with_formatted`], with a spacing-scale keyword resolved the way
/// [`crate::resolve_spacing`] does (`"md"` → `var(--rinch-spacing-md)`): what
/// a reactive style shorthand (`p: {|| …}`) writes.
#[doc(hidden)]
pub fn with_formatted_spacing<T: Display + ?Sized, R>(
    value: &T,
    write: impl FnOnce(&str) -> R,
) -> R {
    lend(|buf| {
        format_into(buf, value);
        match crate::spacing_var(buf) {
            Some(var) => write(var),
            None => write(buf),
        }
    })
}

/// Replace `buf`'s text with `value`'s `Display` text.
fn format_into<T: Display + ?Sized>(buf: &mut String, value: &T) {
    buf.clear();
    fmt::Write::write_fmt(buf, format_args!("{value}"))
        .expect("a Display implementation returned an error unexpectedly");
}

/// Run `f` with the thread's scratch buffer, or a fresh one while it is lent
/// out (or the thread is being torn down), and put it back afterwards if it
/// is within [`SCRATCH_KEEP`].
fn lend<R>(f: impl FnOnce(&mut String) -> R) -> R {
    let mut buf = SCRATCH.try_with(Cell::take).unwrap_or_default();
    let out = f(&mut buf);
    if buf.capacity() <= SCRATCH_KEEP {
        // A nested use's buffer, if one was put back meanwhile, is dropped.
        let _ = SCRATCH.try_with(|slot| slot.set(buf));
    }
    out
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

    fn formatted<T: Display + ?Sized>(value: &T) -> String {
        with_formatted(value, str::to_owned)
    }

    #[test]
    fn the_text_is_to_string_s() {
        assert_eq!(formatted(&Wave(3)), Wave(3).to_string());
        assert_eq!(formatted("short"), "short");
        assert_eq!(formatted(&String::from("owned")), "owned");
        assert_eq!(formatted(&1.5_f32), 1.5_f32.to_string());
        assert_eq!(formatted(&true), "true");
        assert_eq!(formatted(&Wave(12345)), Wave(12345).to_string());
        assert_eq!(formatted(""), "", "an empty value replaces a longer one");
    }

    #[test]
    fn the_scratch_keeps_its_room_up_to_the_bound() {
        with_formatted(&Wave(10), |_| ());
        let room = || {
            SCRATCH.with(|s| {
                let b = s.take();
                let room = (b.as_ptr(), b.capacity());
                s.set(b);
                room
            })
        };
        let before = room();
        with_formatted(&Wave(11), |_| ());
        with_formatted("x", |_| ());
        assert_eq!(room(), before, "reused, not reallocated");

        let huge = "x".repeat(SCRATCH_KEEP + 1);
        assert_eq!(with_formatted(huge.as_str(), str::len), SCRATCH_KEEP + 1);
        assert!(
            room().1 <= SCRATCH_KEEP,
            "a huge value's buffer is not kept"
        );
    }

    #[test]
    fn a_nested_use_gets_its_own_buffer() {
        let outer = with_formatted("outer", |o| {
            let inner = with_formatted("inner", str::to_owned);
            format!("{o}+{inner}")
        });
        assert_eq!(outer, "outer+inner");
    }

    #[test]
    fn spacing_matches_resolve_spacing() {
        for v in ["xs", "sm", "md", "lg", "xl", "12px", "", "mdx", "auto"] {
            let got = with_formatted_spacing(v, str::to_owned);
            assert_eq!(got, crate::resolve_spacing(v), "{v:?}");
        }
    }
}
