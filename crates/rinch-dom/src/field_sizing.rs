//! `field-sizing` (#3203): `content` sizes a `<textarea>` by its value's
//! laid-out lines instead of its `rows` and `cols`, as Chrome does.
//!
//! Stylo 0.22's servo build drops the property (a Gecko-only longhand), so
//! it is carried through the cascade the way the `-webkit-` properties are
//! (`crate::webkit_box::rewrite`): every valid `field-sizing` declaration
//! becomes `--rinch-field-sizing` in the same rule, with its `!important`,
//! so origin, specificity, order and importance are the cascade's own. An
//! `@supports (field-sizing: content)` prelude is rewritten the same way
//! ([`supports_prelude`]), so it holds as in Chrome.
//!
//! `field-sizing` does **not** inherit, and a custom property does, so the
//! value is read from the element's own winning declaration
//! ([`crate::own_declaration::own_winner`]), never from the inherited
//! custom property: a `<div style="field-sizing: content">` does not size
//! the `<textarea>` inside it (Chrome 158 computes `fixed` there). `inherit`
//! takes the parent's computed value; `initial`, `unset` and `revert` are
//! `fixed`. A `var()` is substituted by the cascade into the custom
//! property and read there ([`crate::own_declaration::substituted`]).
//!
//! What the value does to layout is in `crate::textarea_sizing`.

use std::borrow::Cow;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::computed_style::ComputedStyle;
use crate::own_declaration::{Declared, contains_ci, custom, has_var, own_winner, substituted};

/// The custom property `field-sizing` is carried in, without its `--`.
pub(crate) const FIELD_SIZING: &str = "rinch-field-sizing";

/// Whether any sheet or inline style has carried a `field-sizing`
/// declaration. Until one has, no element is looked at: a page that never
/// writes the property pays nothing in its cascade.
static SEEN: AtomicBool = AtomicBool::new(false);

/// Whether a `field-sizing` declaration has ever been carried ([`SEEN`]).
pub(crate) fn seen() -> bool {
    SEEN.load(Ordering::Relaxed)
}

/// Record that a `field-sizing` declaration was carried.
pub(crate) fn note() {
    SEEN.store(true, Ordering::Relaxed);
}

/// A `field-sizing` value Chrome accepts: `content`, `fixed`, a CSS-wide
/// keyword, or a `var()` (checked once substituted). Anything else is left
/// as written, so Stylo drops it, as Chrome drops it.
pub(crate) fn valid(v: &str) -> bool {
    is_keyword(v) || crate::webkit_box::is_wide_keyword(v) || has_var(v)
}

fn is_keyword(v: &str) -> bool {
    v.eq_ignore_ascii_case("content") || v.eq_ignore_ascii_case("fixed")
}

/// An `@supports` prelude with each `field-sizing: content|fixed` condition
/// carried into `--rinch-field-sizing`, so it holds as in Chrome 158; any
/// other value (`field-sizing: bogus`) is left, so it fails as it does in
/// Chrome. A prelude that does not name the property is borrowed.
pub(crate) fn supports_prelude(prelude: &str) -> Cow<'_, str> {
    const NAME: &str = "field-sizing";
    if !contains_ci(prelude, NAME) {
        return Cow::Borrowed(prelude);
    }
    let mut out = String::with_capacity(prelude.len() + 16);
    let mut rest = prelude;
    while let Some(at) = find_ci(rest, NAME) {
        let (before, from) = rest.split_at(at);
        out.push_str(before);
        let after = &from[NAME.len()..];
        // The name itself, not the tail of a longer one (`--x-field-sizing`).
        let standalone = !before
            .chars()
            .next_back()
            .is_some_and(|c| c == '-' || c.is_ascii_alphanumeric());
        let value = after
            .trim_start()
            .strip_prefix(':')
            .and_then(|v| v.split(')').next())
            .map(str::trim);
        if standalone && value.is_some_and(is_keyword) {
            out.push_str("--");
            out.push_str(FIELD_SIZING);
        } else {
            out.push_str(&from[..NAME.len()]);
        }
        rest = after;
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// The byte offset of the first ASCII-case-insensitive `needle` in
/// `haystack`.
fn find_ci(haystack: &str, needle: &str) -> Option<usize> {
    haystack
        .as_bytes()
        .windows(needle.len())
        .position(|w| w.eq_ignore_ascii_case(needle.as_bytes()))
}

/// Whether the element or an ancestor declares `field-sizing`: the custom
/// property inherits, so a declaration on the element is in its computed
/// map. Everything else keeps the initial `fixed` without a look-up.
pub(crate) fn may_declare(cv: &style::properties::ComputedValues) -> bool {
    seen() && {
        let props = cv.custom_properties();
        !(props.inherited.is_empty() && props.non_inherited.is_empty())
            && props
                .get(
                    style::properties_and_values::rule::Descriptors::unregistered(),
                    &style::Atom::from(FIELD_SIZING),
                )
                .is_some()
    }
}

/// Set `style.field_sizing_content` from the element's own winning
/// `field-sizing` declaration; `parent` is the parent element's style, for
/// `inherit`. An element that declares none keeps `fixed`, whatever its
/// ancestors declare.
pub(crate) fn apply(
    cv: &style::properties::ComputedValues,
    guard: &style::shared_lock::SharedRwLockReadGuard,
    parent: Option<&ComputedStyle>,
    style: &mut ComputedStyle,
) {
    use style::properties::CSSWideKeyword;
    style.field_sizing_content =
        own_winner(cv, guard, |d| custom(d, FIELD_SIZING)).is_some_and(|d| {
            match substituted(cv, FIELD_SIZING, d) {
                Declared::Value(v) => v.eq_ignore_ascii_case("content"),
                Declared::Keyword(CSSWideKeyword::Inherit) => {
                    parent.is_some_and(|p| p.field_sizing_content)
                }
                Declared::Keyword(_) => false,
            }
        });
}

#[cfg(test)]
mod tests {
    use super::supports_prelude;

    #[test]
    fn a_supports_condition_on_a_valid_value_is_carried() {
        assert_eq!(
            supports_prelude("@supports (Field-Sizing: content) {"),
            "@supports (--rinch-field-sizing: content) {"
        );
        assert_eq!(
            supports_prelude("@supports not (field-sizing:fixed) {"),
            "@supports not (--rinch-field-sizing:fixed) {"
        );
    }

    #[test]
    fn an_invalid_value_or_a_longer_name_is_left() {
        assert_eq!(
            supports_prelude("@supports (field-sizing: bogus) {"),
            "@supports (field-sizing: bogus) {"
        );
        assert_eq!(
            supports_prelude("@supports (--my-field-sizing: content) {"),
            "@supports (--my-field-sizing: content) {"
        );
    }
}
