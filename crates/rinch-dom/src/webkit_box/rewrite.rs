//! Rewriting CSS text before Stylo parses it: each Gecko-only declaration
//! into the custom property that carries it through the cascade (see the
//! module docs of [`super`]), and `@supports` preludes the same way.

use std::borrow::Cow;

use super::values::*;
use super::*;
use crate::own_declaration::{contains_ci, has_var};

pub(super) fn valid_text_color(v: &str) -> bool {
    is_wide_keyword(v)
        || has_var(v)
        || crate::layout::parse_color_with_current(v, peniko::Color::BLACK).is_some()
}

pub(super) fn valid_stroke_width(v: &str) -> bool {
    is_wide_keyword(v) || has_var(v) || parse_stroke_width(v, 16.0).is_some()
}

pub(super) fn valid_paint_order(v: &str) -> bool {
    is_wide_keyword(v) || has_var(v) || crate::paint::parse_paint_order(v).is_some()
}

/// Whether `css` holds anything [`rewrite_list`] rewrites.
pub(super) fn wanted(css: &str) -> bool {
    contains_ci(css, "-webkit-")
        || contains_ci(css, "paint-order")
        || contains_ci(css, "background-clip")
        || contains_ci(css, "hyphens")
        || contains_ci(css, "accent-color")
        || contains_ci(css, "word-break")
        || contains_ci(css, "text-indent")
        || contains_ci(css, "field-sizing")
        || contains_ci(css, "transform-box")
        // `display: var(--d)` may name `-webkit-box` (#2870).
        || (contains_ci(css, "display") && has_var(css))
}

/// `value` without a trailing `!important`, and whether it had one.
pub(super) fn split_important(value: &str) -> (&str, bool) {
    let t = value.trim_end();
    if let Some(bang) = t.rfind('!')
        && t[bang + 1..].trim().eq_ignore_ascii_case("important")
    {
        return (&t[..bang], true);
    }
    (value, false)
}

/// A `-webkit-line-clamp` value as Chrome parses it: `none` or an integer
/// of at least 1.
pub(super) fn valid_clamp(v: &str) -> bool {
    v.eq_ignore_ascii_case("none")
        || is_wide_keyword(v)
        || has_var(v)
        || v.strip_prefix('+')
            .unwrap_or(v)
            .parse::<u32>()
            .is_ok_and(|n| n >= 1)
}

/// A `-webkit-box-flex` value: a non-negative number.
pub(super) fn valid_flex(v: &str) -> bool {
    is_wide_keyword(v) || has_var(v) || parse_flex(v).is_some()
}

pub(super) fn valid_keyword<T>(v: &str, parse: impl Fn(&str) -> Option<T>) -> bool {
    is_wide_keyword(v) || has_var(v) || parse(v).is_some()
}

pub(super) fn valid_hyphens(v: &str) -> bool {
    ["none", "manual", "auto"]
        .iter()
        .any(|k| v.eq_ignore_ascii_case(k))
        || is_wide_keyword(v)
        || has_var(v)
}

pub(super) fn valid_accent_color(v: &str) -> bool {
    v.eq_ignore_ascii_case("auto")
        || [false, true]
            .iter()
            .all(|&dark| light_dark_branch(v, dark).is_some_and(|v| valid_text_color(&v)))
}

/// `value` with every `light-dark()` in it replaced by the colour it names
/// under a `dark` scheme, or a light one. Stylo computes `light-dark()` only
/// for a declaration it cascades itself, so a colour carried in a custom
/// property (`accent-color`) is chosen here. `None` where one of them is not
/// closed or does not name two colours.
pub(crate) fn light_dark_branch(value: &str, dark: bool) -> Option<Cow<'_, str>> {
    const OPEN: &str = "light-dark(";
    let mut value = Cow::Borrowed(value);
    loop {
        // ASCII lowercasing keeps every byte where it is.
        let Some(start) = value.to_ascii_lowercase().find(OPEN) else {
            return Some(value);
        };
        let args = start + OPEN.len();
        let (mut depth, mut comma, mut end) = (0, None, None);
        for (i, byte) in value.bytes().enumerate().skip(args) {
            match byte {
                b'(' => depth += 1,
                b')' if depth == 0 => {
                    end = Some(i);
                    break;
                }
                b')' => depth -= 1,
                b',' if depth == 0 && comma.replace(i).is_some() => return None,
                _ => {}
            }
        }
        let (comma, end) = (comma?, end?);
        let branch = if dark {
            &value[comma + 1..end]
        } else {
            &value[args..comma]
        };
        let chosen = format!("{}{}{}", &value[..start], branch.trim(), &value[end + 1..]);
        value = Cow::Owned(chosen);
    }
}

pub(super) fn valid_word_break(v: &str) -> bool {
    ["normal", "break-all", "keep-all", "break-word"]
        .iter()
        .any(|k| v.eq_ignore_ascii_case(k))
        || is_wide_keyword(v)
        || has_var(v)
}

pub(super) fn valid_orient(v: &str) -> bool {
    ["horizontal", "vertical", "inline-axis", "block-axis"]
        .iter()
        .any(|k| v.eq_ignore_ascii_case(k))
        || is_wide_keyword(v)
        || has_var(v)
}

/// Split a declaration list at its top-level `;`s (outside strings,
/// brackets and comments). The pieces keep their text; the `;`s are not in
/// them.
pub(super) fn split_declarations(list: &str) -> Vec<&str> {
    let bytes = list.as_bytes();
    let mut out = Vec::new();
    let (mut start, mut depth, mut i) = (0, 0i32, 0);
    while i < bytes.len() {
        match bytes[i] {
            b'"' | b'\'' => {
                let q = bytes[i];
                i += 1;
                while i < bytes.len() && bytes[i] != q {
                    i += if bytes[i] == b'\\' { 2 } else { 1 };
                }
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                i = list[i + 2..]
                    .find("*/")
                    .map_or(bytes.len(), |e| i + 2 + e + 1);
            }
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b';' if depth <= 0 => {
                out.push(&list[start..i]);
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    out.push(&list[start.min(list.len())..]);
    out
}

/// Rewrite one declaration list (a rule's body or an inline `style`).
pub(super) fn rewrite_list(list: &str, out: &mut String) {
    let decls = split_declarations(list);
    // `(lead, name, value)`: the lead is the text before the name (white
    // space, a comment), kept as it is.
    let parsed: Vec<Option<(&str, String, &str)>> = decls
        .iter()
        .map(|d| {
            let colon = d.find(':')?;
            let pre = &d[..colon];
            let after_comment = pre.rfind("*/").map_or(0, |e| e + 2);
            let name = pre[after_comment..].trim_start();
            let lead = &d[..colon - name.len()];
            Some((lead, name.trim_end().to_ascii_lowercase(), &d[colon + 1..]))
        })
        .collect();
    for (i, (decl, parsed)) in decls.iter().zip(&parsed).enumerate() {
        if i > 0 {
            out.push(';');
        }
        let Some((lead, name, value)) = parsed else {
            out.push_str(decl);
            continue;
        };
        let (v, important) = split_important(value);
        let v = v.trim();
        let bang = if important { " !important" } else { "" };
        match name.as_str() {
            "-webkit-line-clamp" if valid_clamp(v) => {
                out.push_str(&format!("{lead}--{CLAMP}: {v}{bang}"));
            }
            "hyphens" if valid_hyphens(v) => {
                if has_var(v) {
                    note_var_rewrite();
                }
                out.push_str(&format!("{lead}--{HYPHENS}: {v}{bang}"));
            }
            // `accent-color` (#3774): inherits, as a custom property does.
            "accent-color" if valid_accent_color(v) => {
                out.push_str(&format!("{lead}--{ACCENT_COLOR}: {v}{bang}"));
            }
            // Every `word-break` is mirrored into `--rinch-word-break`, in
            // the same rule with the same importance, so its computed value
            // is the winning declaration's (both inherit): an element's own
            // `normal` replaces an inherited `break-word`. Stylo is given
            // `normal` for `break-word`, its `word-break` half.
            "word-break" if valid_word_break(v) => {
                if has_var(v) {
                    note_var_rewrite();
                }
                let stylo = if v.eq_ignore_ascii_case("break-word") {
                    "normal"
                } else {
                    v
                };
                out.push_str(&format!(
                    "{lead}word-break: {stylo}{bang}; --{WORD_BREAK}: {v}{bang}"
                ));
            }
            // Every `text-indent` is mirrored into `--rinch-text-indent`
            // (its keywords, or `none`), so an element's own value replaces
            // an inherited `hanging`; Stylo is given the length alone.
            // A `var()` may substitute keywords Stylo's servo build drops the
            // declaration over (#2870): Stylo gets it as written, and the
            // mirror carries it behind [`VAR_MARKER`] to be split once the
            // cascade has substituted it (`ComputedStyle::from_stylo`).
            "text-indent" if has_var(v) => {
                note_var_rewrite();
                out.push_str(&format!("{decl}; --{TEXT_INDENT}: {VAR_MARKER} {v}{bang}"));
            }
            "text-indent" => match split_text_indent(v) {
                Some((length, keywords)) => out.push_str(&format!(
                    "{lead}text-indent: {length}{bang}; --{TEXT_INDENT}: {keywords}{bang}"
                )),
                None => out.push_str(decl),
            },
            // The text-paint properties (#2719): each into its custom
            // property, in the same rule with the same importance.
            "-webkit-text-fill-color" if valid_text_color(v) => {
                note_text_paint();
                out.push_str(&format!("{lead}--{TEXT_FILL_COLOR}: {v}{bang}"));
            }
            "-webkit-text-stroke-color" if valid_text_color(v) => {
                note_text_paint();
                out.push_str(&format!("{lead}--{TEXT_STROKE_COLOR}: {v}{bang}"));
            }
            "-webkit-text-stroke-width" if valid_stroke_width(v) => {
                note_text_paint();
                out.push_str(&format!("{lead}--{TEXT_STROKE_WIDTH}: {v}{bang}"));
            }
            // A shorthand with a `var()` in it cannot be split until the
            // cascade has substituted it (#2820): both custom properties
            // carry the whole value behind [`STROKE_SHORTHAND`], and each is
            // split where it is read ([`stroke_half`]).
            "-webkit-text-stroke" if has_var(v) => {
                note_text_paint();
                out.push_str(&format!(
                    "{lead}--{TEXT_STROKE_WIDTH}: {STROKE_SHORTHAND} {v}{bang}; --{TEXT_STROKE_COLOR}: {STROKE_SHORTHAND} {v}{bang}"
                ));
            }
            "-webkit-text-stroke" => match split_text_stroke(v) {
                Some((width, color)) => {
                    note_text_paint();
                    out.push_str(&format!(
                        "{lead}--{TEXT_STROKE_WIDTH}: {width}{bang}; --{TEXT_STROKE_COLOR}: {color}{bang}"
                    ));
                }
                None => out.push_str(decl),
            },
            "paint-order" if valid_paint_order(v) => {
                note_text_paint();
                out.push_str(&format!("{lead}--{PAINT_ORDER}: {v}{bang}"));
            }
            // A list holding `text`, which Stylo's servo build drops whole:
            // into `--rinch-background-clip`. Any other list is Stylo's own
            // `background-clip`, which [`apply`] reads as "not text".
            "background-clip" | "-webkit-background-clip"
                if parse_background_clip_text(v).is_some() =>
            {
                note_text_paint();
                out.push_str(&format!("{lead}--{BACKGROUND_CLIP}: {v}{bang}"));
            }
            // A list holding a `var()` (#2820) is Stylo's, and mirrored: the
            // marker's substituted value says whether it holds `text`
            // ([`apply`]); Stylo's own longhand draws any other list.
            "background-clip" | "-webkit-background-clip" if has_var(v) => {
                note_text_paint();
                out.push_str(&format!("{decl}; --{BACKGROUND_CLIP}: {v}{bang}"));
            }
            // A CSS-wide keyword is Stylo's too, and mirrored, so that
            // `inherit` under a text-clipped parent inherits `text`
            // ([`apply`] reads the keyword off the marker, which follows).
            "background-clip" | "-webkit-background-clip" if is_wide_keyword(v) => {
                out.push_str(&format!("{decl}; --{BACKGROUND_CLIP}: {v}{bang}"));
            }
            // `field-sizing` (#3203): read back off the element's own
            // declaration (`crate::field_sizing::apply`).
            "field-sizing" if crate::field_sizing::valid(v) => {
                crate::field_sizing::note();
                let name = crate::field_sizing::FIELD_SIZING;
                out.push_str(&format!("{lead}--{name}: {v}{bang}"));
            }
            // `transform-box` (#3308): read back off the element's own
            // declaration (`crate::transform_box::apply`).
            "transform-box" if crate::transform_box::valid(v) => {
                crate::transform_box::note();
                let name = crate::transform_box::TRANSFORM_BOX;
                out.push_str(&format!("{lead}--{name}: {v}{bang}"));
            }
            "-webkit-box-orient" if valid_orient(v) => {
                out.push_str(&format!("{lead}--{ORIENT}: {v}{bang}"));
            }
            "-webkit-box-flex" if valid_flex(v) => {
                out.push_str(&format!("{lead}--{FLEX}: {v}{bang}"));
            }
            "-webkit-box-pack" if valid_keyword(v, parse_pack) => {
                out.push_str(&format!("{lead}--{PACK}: {v}{bang}"));
            }
            "-webkit-box-align" if valid_keyword(v, parse_align) => {
                out.push_str(&format!("{lead}--{ALIGN}: {v}{bang}"));
            }
            "-webkit-box-direction" if valid_keyword(v, parse_direction) => {
                out.push_str(&format!("{lead}--{DIRECTION}: {v}{bang}"));
            }
            "display"
                if v.eq_ignore_ascii_case("-webkit-box")
                    || v.eq_ignore_ascii_case("-webkit-inline-box") =>
            {
                let (stylo, marker) = if v.eq_ignore_ascii_case("-webkit-inline-box") {
                    ("inline-block", "-webkit-inline-box")
                } else {
                    ("flow-root", "-webkit-box")
                };
                out.push_str(&format!(
                    "{lead}display: {stylo}{bang}; --{DISPLAY}: {marker}{bang}"
                ));
            }
            // A `var()` may substitute `-webkit-box` (#2870): Stylo gets the
            // declaration as written (and makes it `inline`, invalid at
            // computed-value time, when it does), and the marker carries
            // the `var()` for [`apply`] to read substituted.
            "display" if has_var(v) => {
                out.push_str(&format!("{decl}; --{DISPLAY}: {v}{bang}"));
            }
            _ => out.push_str(decl),
        }
    }
}

/// An `@supports` prelude with the spellings [`rewrite_list`] rewrites
/// rewritten the same way, so `@supports (-webkit-line-clamp: 2)` holds as
/// it does in Chrome; any other prelude as it is. A `field-sizing` condition
/// is carried by `crate::field_sizing::supports_prelude` (#3203), a
/// `transform-box` one by `crate::transform_box::supports_prelude` (#3308).
pub(super) fn supports_prelude(prelude: &str) -> Cow<'_, str> {
    if !contains_ci(prelude, "@supports") {
        return Cow::Borrowed(prelude);
    }
    let prelude = match crate::field_sizing::supports_prelude(prelude) {
        Cow::Borrowed(p) => crate::transform_box::supports_prelude(p),
        Cow::Owned(p) => Cow::Owned(crate::transform_box::supports_prelude(&p).into_owned()),
    };
    let prelude = match prelude {
        Cow::Borrowed(p) => accent_supports(p),
        Cow::Owned(p) => Cow::Owned(accent_supports(&p).into_owned()),
    };
    if !contains_ci(&prelude, "-webkit-") {
        return prelude;
    }
    Cow::Owned(
        // The property names first, held apart so the display value's
        // `-webkit-box` does not match inside them.
        prelude
            .replace("-webkit-line-clamp", "\u{0}C")
            .replace("-webkit-box-orient", "\u{0}O")
            .replace("-webkit-box-flex", "\u{0}F")
            .replace("-webkit-box-pack", "\u{0}P")
            .replace("-webkit-box-align", "\u{0}A")
            .replace("-webkit-box-direction", "\u{0}D")
            .replace("-webkit-inline-box", "inline-block")
            .replace("-webkit-box", "flow-root")
            .replace("\u{0}C", &format!("--{CLAMP}"))
            .replace("\u{0}O", &format!("--{ORIENT}"))
            .replace("\u{0}F", &format!("--{FLEX}"))
            .replace("\u{0}P", &format!("--{PACK}"))
            .replace("\u{0}A", &format!("--{ALIGN}"))
            .replace("\u{0}D", &format!("--{DIRECTION}")),
    )
}

/// `@supports (accent-color: …)` holds for a value rinch reads (#3774).
fn accent_supports(prelude: &str) -> Cow<'_, str> {
    crate::own_declaration::carry_supports_condition(
        prelude,
        "accent-color",
        ACCENT_COLOR,
        valid_accent_color,
    )
}

/// `css` with the three Gecko-only spellings rewritten into declarations
/// Stylo's servo build keeps (see the module docs). `css` is a style sheet,
/// or with `inline` an inline `style` declaration list. Borrowed unchanged
/// when it has neither `-webkit-` nor `hyphens` in it.
pub(crate) fn rewrite(css: &str, inline: bool) -> Cow<'_, str> {
    if !wanted(css) {
        return Cow::Borrowed(css);
    }
    let mut out = String::with_capacity(css.len() + 64);
    if inline {
        rewrite_list(css, &mut out);
        return Cow::Owned(out);
    }
    // A sheet: each run of text up to a `}` (or the end) after the last
    // `{` is a declaration list; up to a `{`, a prelude, copied as it is.
    let bytes = css.as_bytes();
    let (mut start, mut i) = (0, 0);
    while i < bytes.len() {
        match bytes[i] {
            b'"' | b'\'' => {
                let q = bytes[i];
                i += 1;
                while i < bytes.len() && bytes[i] != q {
                    i += if bytes[i] == b'\\' { 2 } else { 1 };
                }
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                i = css[i + 2..]
                    .find("*/")
                    .map_or(bytes.len(), |e| i + 2 + e + 1);
            }
            b'{' => {
                out.push_str(&supports_prelude(&css[start..=i]));
                start = i + 1;
            }
            b'}' => {
                let list = &css[start..i];
                if wanted(list) {
                    rewrite_list(list, &mut out);
                } else {
                    out.push_str(list);
                }
                out.push('}');
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    let rest = &css[start.min(css.len())..];
    if wanted(rest) {
        rewrite_list(rest, &mut out);
    } else {
        out.push_str(rest);
    }
    Cow::Owned(out)
}
