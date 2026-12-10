//! Reading a property rinch carries through the cascade in a custom property
//! (`crate::webkit_box::rewrite`) back off the element's **own** winning
//! declaration, for the carried properties that do not inherit: a custom
//! property's computed value inherits, so a parent's declaration would leak
//! into its children. [`own_winner`] walks the element's matched rule nodes
//! in Stylo's cascade order; [`substituted`] reads a `var()` value as the
//! cascade substituted it. Used by `webkit_box::apply` (#1703, #2719, #2820)
//! and `field_sizing` (#3203). Split out of `webkit_box.rs`.

/// Whether `haystack` contains `needle` (ASCII lower case), ignoring ASCII
/// case.
pub(crate) fn contains_ci(haystack: &str, needle: &str) -> bool {
    haystack
        .as_bytes()
        .windows(needle.len())
        .any(|w| w.eq_ignore_ascii_case(needle.as_bytes()))
}

pub(crate) fn has_var(v: &str) -> bool {
    contains_ci(v, "var(")
}

/// The byte offset of the first ASCII-case-insensitive `needle` in
/// `haystack`.
fn find_ci(haystack: &str, needle: &str) -> Option<usize> {
    haystack
        .as_bytes()
        .windows(needle.len())
        .position(|w| w.eq_ignore_ascii_case(needle.as_bytes()))
}

/// An `@supports` prelude with each `name: value` condition whose value
/// `accepts` carried into `--carried` (the custom property `name` is
/// rewritten into), so it holds as in Chrome; any other value
/// (`field-sizing: bogus`) is left, so it fails as it does there. A prelude
/// that does not name the property is borrowed. Used for `field-sizing`
/// (#3203) and `transform-box` (#3308).
pub(crate) fn carry_supports_condition<'a>(
    prelude: &'a str,
    name: &str,
    carried: &str,
    accepts: impl Fn(&str) -> bool,
) -> std::borrow::Cow<'a, str> {
    use std::borrow::Cow;
    if !contains_ci(prelude, name) {
        return Cow::Borrowed(prelude);
    }
    let mut out = String::with_capacity(prelude.len() + 16);
    let mut rest = prelude;
    while let Some(at) = find_ci(rest, name) {
        let (before, from) = rest.split_at(at);
        out.push_str(before);
        let after = &from[name.len()..];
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
        if standalone && value.is_some_and(&accepts) {
            out.push_str("--");
            out.push_str(carried);
        } else {
            out.push_str(&from[..name.len()]);
        }
        rest = after;
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// What wins the cascade on the element itself among the declarations
/// `pick` recognises: Stylo's own order (`DeclarationIterator` in its
/// `cascade.rs`) — the rule nodes from the most to the least important, and
/// in a block the later declaration first, each at its node's importance.
pub(crate) fn own_winner<T>(
    cv: &style::properties::ComputedValues,
    guard: &style::shared_lock::SharedRwLockReadGuard,
    mut pick: impl FnMut(&style::properties::PropertyDeclaration) -> Option<T>,
) -> Option<T> {
    for node in cv.rules().self_and_ancestors() {
        let Some(source) = node.style_source() else {
            continue;
        };
        let important = node.importance().important();
        for (decl, importance) in source.read(guard).declaration_importance_iter().rev() {
            if importance.important() != important {
                continue;
            }
            if let Some(t) = pick(decl) {
                return Some(t);
            }
        }
    }
    None
}

/// Whether an element with no computed value for the rewritten custom
/// property `name` takes its parent's value of the property it carries
/// (#2820): unless its own winning declaration is `initial` (or reverts),
/// the value is missing because a `var()` in it failed to substitute (or an
/// ancestor's did), which Chrome treats as `unset` and so, for these
/// inherited properties, `inherit`.
pub(crate) fn own_declaration_inherits(
    cv: &style::properties::ComputedValues,
    guard: &style::shared_lock::SharedRwLockReadGuard,
    name: &str,
) -> bool {
    use style::properties::CSSWideKeyword;
    let keyword = match own_winner(cv, guard, |d| custom(d, name)) {
        None => return true,
        // A `var()` whose fallback is a CSS-wide keyword and whose custom
        // property is missing substitutes the keyword, which Chrome applies
        // (#2870).
        Some(Declared::Value(v)) => match fallback_keyword(cv, &v) {
            Some(k) => k,
            None => return true,
        },
        Some(Declared::Keyword(k)) => k,
    };
    matches!(keyword, CSSWideKeyword::Inherit | CSSWideKeyword::Unset)
}

/// The CSS-wide keyword `v` substitutes when it is a `var()` (or a chain of
/// them, `var(--a, var(--b, initial))`) whose custom properties are missing
/// on the element and whose last fallback is the keyword (#2870).
pub(crate) fn fallback_keyword(
    cv: &style::properties::ComputedValues,
    v: &str,
) -> Option<style::properties::CSSWideKeyword> {
    use style::properties::CSSWideKeyword;
    let v = v.trim();
    let inner = v
        .get(..4)
        .filter(|p| p.eq_ignore_ascii_case("var("))
        .and_then(|_| v[4..].strip_suffix(')'))?;
    let (name, fallback) = inner.split_once(',')?;
    let name = name.trim().strip_prefix("--")?;
    let defined = cv
        .custom_properties()
        .get(
            style::properties_and_values::rule::Descriptors::unregistered(),
            &style::Atom::from(name),
        )
        .is_some();
    if defined {
        return None;
    }
    let fallback = fallback.trim();
    CSSWideKeyword::from_ident(fallback)
        .ok()
        .or_else(|| fallback_keyword(cv, fallback))
}

/// Whether the element itself declares the rewritten custom property
/// `name`.
pub(crate) fn own_declares(
    cv: &style::properties::ComputedValues,
    guard: &style::shared_lock::SharedRwLockReadGuard,
    name: &str,
) -> bool {
    own_winner(cv, guard, |d| custom(d, name)).is_some()
}

/// A rewritten custom property's declared text, or its CSS-wide keyword.
pub(crate) enum Declared {
    Value(String),
    Keyword(style::properties::CSSWideKeyword),
}

/// `declared`, with a value holding a `var()` replaced by the custom
/// property's computed value on the element (#2820): the cascade has
/// substituted it there, and since the element's own declaration won, that
/// value is this declaration's. A substitution that failed left the custom
/// property unset, which for these properties (none inherits) is `initial`.
pub(crate) fn substituted(
    cv: &style::properties::ComputedValues,
    name: &str,
    declared: Declared,
) -> Declared {
    match declared {
        Declared::Value(v) if has_var(&v) => cv
            .custom_properties()
            .get(
                style::properties_and_values::rule::Descriptors::unregistered(),
                &style::Atom::from(name),
            )
            .map_or(
                Declared::Keyword(style::properties::CSSWideKeyword::Initial),
                |v| Declared::Value(v.to_variable_value().css.trim().to_owned()),
            ),
        d => d,
    }
}

pub(crate) fn custom(
    decl: &style::properties::PropertyDeclaration,
    name: &str,
) -> Option<Declared> {
    use style::properties::{CustomDeclarationValue, PropertyDeclaration};
    let PropertyDeclaration::Custom(c) = decl else {
        return None;
    };
    if &*c.name != name {
        return None;
    }
    Some(match &c.value {
        CustomDeclarationValue::Unparsed(v) => Declared::Value(v.css.trim().to_owned()),
        CustomDeclarationValue::Parsed(_) => return None,
        CustomDeclarationValue::CSSWideKeyword(k) => Declared::Keyword(*k),
    })
}
