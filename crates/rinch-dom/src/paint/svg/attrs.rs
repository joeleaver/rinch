//! The SVG properties the painter still reads from the element itself, not
//! from its computed style: `opacity` as a presentation attribute,
//! `vector-effect` and `paint-order` (Gecko-only in Stylo's servo build, so
//! the cascade has none of them). A `var()` in one is substituted from the
//! element's computed custom properties.

use super::geometry::parse_svg_number;
use crate::node::Node;

/// A property `el` declares, parsed by `parse`: its inline `style`
/// declaration, which beats the presentation attribute, else the attribute;
/// every `var()` substituted from the element's computed custom properties.
/// `None` — take the parent's value — for no declaration, for
/// `inherit`/`unset`/`initial` (the last approximated as `inherit`), for a
/// `var()` that resolves to nothing usable
/// (invalid at computed-value time), and for an attribute that does not
/// parse (ignored, as SVG ignores a bad presentation attribute). A literal
/// `style` value that does not parse is dropped as a browser drops it while
/// parsing, so the attribute applies.
///
/// Only for what the cascade does not carry (see the module doc): a
/// stylesheet rule is not read. The paint properties are the cascade's
/// (`ComputedStyle::svg`, #3308).
pub(super) fn declared<T>(node: &Node, name: &str, parse: impl Fn(&str) -> Option<T>) -> Option<T> {
    if let Some(style) = node.attributes().get("style")
        && style.contains(name)
        && let Some(value) = rinch_core::dom::split_declarations(style)
            .into_iter()
            .find_map(|(k, v)| (k == name).then_some(v))
    {
        let value = strip_important(&value).trim();
        if has_var(value) {
            return substitute_vars(node, value, 0).and_then(|v| parse(v.trim()));
        }
        if is_css_wide_keyword(value) {
            return None;
        }
        if let Some(v) = parse(value) {
            return Some(v);
        }
    }
    let attr = node.attributes().get(name)?;
    if has_var(attr) {
        substitute_vars(node, attr, 0).and_then(|v| parse(v.trim()))
    } else {
        parse(attr.trim())
    }
}

/// Whether `node`'s inline `style` declares `name`.
pub(super) fn declares_in_style(node: &Node, name: &str) -> bool {
    node.attributes().get("style").is_some_and(|style| {
        style.contains(name)
            && rinch_core::dom::split_declarations(style)
                .iter()
                .any(|(k, _)| k == name)
    })
}

fn is_css_wide_keyword(v: &str) -> bool {
    ["inherit", "unset", "initial", "revert", "revert-layer"]
        .iter()
        .any(|k| v.eq_ignore_ascii_case(k))
}

/// A shape's or group's `opacity`. Stylo resolves the CSS property (a
/// stylesheet rule or the `style` attribute) into `computed_style.opacity`;
/// the presentation attribute applies under neither. A CSS declaration of
/// exactly `1` in a stylesheet cannot be told from none, so the attribute
/// wins there.
pub(super) fn element_opacity(node: &Node) -> f32 {
    let css = node.computed_style.opacity;
    if css < 1.0 || declares_in_style(node, "opacity") {
        return css;
    }
    declared(node, "opacity", parse_alpha).unwrap_or(1.0)
}

/// Whether a shape declares `vector-effect: non-scaling-stroke` (the other
/// SVG 2 values, which Chrome does not implement either, are `none`). The
/// property does not inherit.
pub(super) fn non_scaling_stroke(node: &Node) -> bool {
    declared(node, "vector-effect", |v| {
        if v.eq_ignore_ascii_case("non-scaling-stroke") {
            Some(true)
        } else if v.eq_ignore_ascii_case("none") {
            Some(false)
        } else {
            None
        }
    })
    .unwrap_or(false)
}

/// An `<alpha-value>` (`fill-opacity`, `stroke-opacity`, `opacity`): a
/// number or a percentage, clamped to `0..=1`.
pub(super) fn parse_alpha(v: &str) -> Option<f32> {
    let (n, rest) = parse_svg_number(v)?;
    let n = match rest {
        "" => n,
        "%" => n / 100.0,
        _ => return None,
    };
    n.is_finite().then(|| n.clamp(0.0, 1.0) as f32)
}

/// `paint-order`: whether the stroke paints before the fill. `normal` is
/// fill, stroke, markers; a list names some of the three once each, the
/// unnamed ones following in that order. `None` when it is no such list.
pub(crate) fn parse_paint_order(v: &str) -> Option<bool> {
    if v.eq_ignore_ascii_case("normal") {
        return Some(false);
    }
    let mut seen: Vec<&str> = Vec::new();
    for t in v.split_ascii_whitespace() {
        let t = ["fill", "stroke", "markers"]
            .into_iter()
            .find(|k| t.eq_ignore_ascii_case(k))?;
        if seen.contains(&t) {
            return None;
        }
        seen.push(t);
    }
    if seen.is_empty() {
        return None;
    }
    let at = |k| seen.iter().position(|t| *t == k);
    Some(match (at("fill"), at("stroke")) {
        (_, None) => false,
        (None, Some(_)) => true,
        (Some(f), Some(s)) => s < f,
    })
}

/// A declaration's value without a trailing `!important`.
fn strip_important(value: &str) -> &str {
    let v = value.trim_end();
    match v.rfind('!') {
        Some(i) if v[i + 1..].trim().eq_ignore_ascii_case("important") => v[..i].trim_end(),
        _ => v,
    }
}

fn has_var(value: &str) -> bool {
    find_var(value).is_some()
}

/// The byte offset of the first `var(` in `value`, any case.
fn find_var(value: &str) -> Option<usize> {
    value
        .as_bytes()
        .windows(4)
        .position(|w| w.eq_ignore_ascii_case(b"var("))
}

/// How deep fallbacks may nest `var()`s: a bound on a crafted value, not a
/// limit anyone meets (a custom property's own value arrives substituted).
const MAX_VAR_DEPTH: u32 = 16;

/// `value` with every `var(--name[, fallback])` replaced by `node`'s computed
/// custom property `--name`, else the fallback (itself substituted). `None`
/// when one has neither, or the text is malformed.
fn substitute_vars(node: &Node, value: &str, depth: u32) -> Option<String> {
    if depth > MAX_VAR_DEPTH {
        return None;
    }
    let mut out = String::new();
    let mut rest = value;
    while let Some(at) = find_var(rest) {
        out.push_str(&rest[..at]);
        let args_start = at + 4;
        // The `)` that closes this `var(`, past any nested parentheses.
        let mut level = 0usize;
        let mut close = None;
        for (i, c) in rest[args_start..].char_indices() {
            match c {
                '(' => level += 1,
                ')' if level == 0 => {
                    close = Some(args_start + i);
                    break;
                }
                ')' => level -= 1,
                _ => {}
            }
        }
        let close = close?;
        let args = &rest[args_start..close];
        let (var_name, fallback) = match args.find(',') {
            Some(i) => (args[..i].trim(), Some(&args[i + 1..])),
            None => (args.trim(), None),
        };
        let prop = var_name.strip_prefix("--")?;
        match custom_property(node, prop) {
            Some(v) => out.push_str(&v),
            None => out.push_str(&substitute_vars(node, fallback?, depth + 1)?),
        }
        rest = &rest[close + 1..];
    }
    out.push_str(rest);
    Some(out)
}

/// `node`'s computed value of the custom property `--name` (`name` without
/// the dashes), already substituted by Stylo; custom properties inherit, so
/// one declared on `:root` or the `<svg>` reaches every shape.
fn custom_property(node: &Node, name: &str) -> Option<String> {
    let data = node.stylo_element_data.borrow();
    let primary = data.as_ref().and_then(|d| d.styles.get_primary())?;
    let atom = style::Atom::from(name);
    primary
        .custom_properties()
        .get(
            style::properties_and_values::rule::Descriptors::unregistered(),
            &atom,
        )
        .map(|v| v.to_variable_value().css.trim().to_string())
}
