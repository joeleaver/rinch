//! `transform-box` (#3308, part 3): the reference box an SVG element's
//! `transform-origin` and percentage `translate`s resolve against
//! (`view-box`, its initial value, or the element's `fill-box` or
//! `stroke-box`). The SVG painter reads it (`paint/svg/transform.rs`).
//!
//! Stylo 0.22's servo build drops the property (a Gecko-only longhand), so
//! it is carried through the cascade the way `field-sizing` is
//! (`crate::field_sizing`, `crate::webkit_box::rewrite`): every valid
//! `transform-box` declaration becomes `--rinch-transform-box` in the same
//! rule, with its `!important`, so origin, specificity, order and importance
//! are the cascade's own, and an `@supports (transform-box: fill-box)`
//! prelude holds as in Chrome ([`supports_prelude`]).
//!
//! `transform-box` does **not** inherit, and a custom property does, so the
//! value is read from the element's own winning declaration
//! ([`crate::own_declaration::own_winner`]): a `<g style="transform-box:
//! fill-box">` does not change its shapes' boxes. `inherit` takes the
//! parent's computed value; `initial`, `unset` and `revert` are `view-box`. A
//! `var()` is substituted by the cascade into the custom property and read
//! there ([`crate::own_declaration::substituted`]); one that substitutes no
//! keyword is `view-box`, as an invalid value at computed-value time is.
//!
//! An HTML box's transform resolves against its border box whatever this
//! says (`paint::compose_node_transform`): only SVG content reads it.

use std::borrow::Cow;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::computed_style::ComputedStyle;
use crate::computed_style::svg::TransformBox;
use crate::own_declaration::{
    Declared, carry_supports_condition, custom, has_var, own_winner, substituted,
};

/// The custom property `transform-box` is carried in, without its `--`.
pub(crate) const TRANSFORM_BOX: &str = "rinch-transform-box";

/// Whether any sheet or inline style has carried a `transform-box`
/// declaration. Until one has, no element is looked at: a page that never
/// writes the property pays nothing in its cascade.
static SEEN: AtomicBool = AtomicBool::new(false);

/// Record that a `transform-box` declaration was carried.
pub(crate) fn note() {
    SEEN.store(true, Ordering::Relaxed);
}

/// A `transform-box` value Chrome accepts: one of the five keywords, a
/// CSS-wide keyword, or a `var()` (checked once substituted). Anything else
/// is left as written, so Stylo drops it, as Chrome drops it.
pub(crate) fn valid(v: &str) -> bool {
    TransformBox::parse(v).is_some() || crate::webkit_box::is_wide_keyword(v) || has_var(v)
}

/// An `@supports` prelude with each `transform-box: <keyword>` condition
/// carried into `--rinch-transform-box`, so it holds as in Chrome.
pub(crate) fn supports_prelude(prelude: &str) -> Cow<'_, str> {
    carry_supports_condition(prelude, "transform-box", TRANSFORM_BOX, |v| {
        TransformBox::parse(v).is_some()
    })
}

/// Whether the element or an ancestor declares `transform-box`: the custom
/// property inherits, so a declaration on the element is in its computed
/// map. Everything else keeps the initial `view-box` without a look-up.
pub(crate) fn may_declare(cv: &style::properties::ComputedValues) -> bool {
    SEEN.load(Ordering::Relaxed) && {
        let props = cv.custom_properties();
        !(props.inherited.is_empty() && props.non_inherited.is_empty())
            && props
                .get(
                    style::properties_and_values::rule::Descriptors::unregistered(),
                    &style::Atom::from(TRANSFORM_BOX),
                )
                .is_some()
    }
}

/// Set `style.transform_box` from the element's own winning
/// `transform-box` declaration; `parent` is the parent element's style, for
/// `inherit`. An element that declares none keeps `view-box`, whatever its
/// ancestors declare.
pub(crate) fn apply(
    cv: &style::properties::ComputedValues,
    guard: &style::shared_lock::SharedRwLockReadGuard,
    parent: Option<&ComputedStyle>,
    style: &mut ComputedStyle,
) {
    use style::properties::CSSWideKeyword;
    style.transform_box = own_winner(cv, guard, |d| custom(d, TRANSFORM_BOX))
        .and_then(|d| match substituted(cv, TRANSFORM_BOX, d) {
            Declared::Value(v) => TransformBox::parse(v.trim()),
            Declared::Keyword(CSSWideKeyword::Inherit) => parent.map(|p| p.transform_box),
            Declared::Keyword(_) => None,
        })
        .unwrap_or_default();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_supports_condition_on_a_keyword_is_carried() {
        assert_eq!(
            supports_prelude("@supports (transform-box: fill-box) {"),
            "@supports (--rinch-transform-box: fill-box) {"
        );
        assert_eq!(
            supports_prelude("@supports (transform-box: bogus) {"),
            "@supports (transform-box: bogus) {"
        );
    }

    #[test]
    fn the_keywords_and_what_they_compute_to_on_svg_content() {
        assert_eq!(TransformBox::parse("Fill-Box"), Some(TransformBox::FillBox));
        assert_eq!(
            TransformBox::parse("content-box"),
            Some(TransformBox::FillBox)
        );
        assert_eq!(
            TransformBox::parse("stroke-box"),
            Some(TransformBox::StrokeBox)
        );
        assert_eq!(
            TransformBox::parse("border-box"),
            Some(TransformBox::StrokeBox)
        );
        assert_eq!(TransformBox::parse("view-box"), Some(TransformBox::ViewBox));
        assert_eq!(TransformBox::parse("padding-box"), None);
        assert!(valid("inherit") && valid("var(--b)") && !valid("bogus"));
    }
}
