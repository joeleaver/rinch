//! Which fields are checked: the `spellcheck` attribute's states, their
//! inheritance, and the `<input>` types that hold prose.

/// The state a `spellcheck` attribute's value names, HTML's enumerated
/// attribute rule: `"true"` and `""` are on, `"false"` is off (ASCII case
/// insensitive), and anything else is the *default* state, which inherits
/// (`None`).
pub fn attribute_state(value: &str) -> Option<bool> {
    if value.is_empty() || value.eq_ignore_ascii_case("true") {
        Some(true)
    } else if value.eq_ignore_ascii_case("false") {
        Some(false)
    } else {
        None
    }
}

/// Whether `spellcheck` is on for `node`: its own state, else its nearest
/// ancestor's that names one (HTML: an element in the default state takes its
/// parent's), else `true` (on by default, as in Chrome).
///
/// `state(n)` is `n`'s [`attribute_state`] (`None` when it has no
/// `spellcheck` attribute), `parent(n)` its parent.
pub fn resolve_inherited<N>(
    node: N,
    parent: impl Fn(&N) -> Option<N>,
    state: impl Fn(&N) -> Option<bool>,
) -> bool {
    let mut cur = Some(node);
    while let Some(n) = cur {
        if let Some(on) = state(&n) {
            return on;
        }
        cur = parent(&n);
    }
    true
}

/// Whether an `<input>` of `type` holds prose to check: no type, `text` and
/// `search` do, and so does an unknown type (HTML falls back to the Text
/// state for one). `password`, `email`, `url`, `number`, `tel` and every
/// other known type do not.
pub fn input_type_is_checked(ty: Option<&str>) -> bool {
    let Some(ty) = ty else { return true };
    let ty = ty.trim();
    if ty.is_empty() || ty.eq_ignore_ascii_case("text") || ty.eq_ignore_ascii_case("search") {
        return true;
    }
    const NOT_PROSE: &[&str] = &[
        "password",
        "email",
        "url",
        "number",
        "tel",
        "hidden",
        "checkbox",
        "radio",
        "file",
        "submit",
        "image",
        "reset",
        "button",
        "color",
        "range",
        "date",
        "datetime-local",
        "month",
        "week",
        "time",
    ];
    !NOT_PROSE.iter().any(|t| ty.eq_ignore_ascii_case(t))
}
