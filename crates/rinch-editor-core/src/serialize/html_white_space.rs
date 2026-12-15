//! Whether an element's whitespace collapses: the part of CSS `white-space`
//! the HTML reader needs (#3096, #3103), read from the element's tag and its
//! `style` attribute.
//!
//! The reader reads no stylesheet, so this is the cascade of one element's
//! inline style over its tag's default and its parent's value:
//!
//! - `<pre>`, `<textarea>`, `<listing>`, `<xmp>` and `<plaintext>` preserve
//!   whitespace by default (the UA stylesheet); any other element inherits.
//! - Both `white-space` and its longhand `white-space-collapse` are read, in
//!   declaration order; the last valid declaration wins, and one marked
//!   `!important` wins over any that is not. A value that is not valid for
//!   its property is dropped, as CSS drops it, so the declaration before it
//!   stands (`white-space: pre-wrap; white-space: bogus` is `pre-wrap`).
//! - `white-space` takes the legacy keywords (`normal`, `nowrap`, `pre`,
//!   `pre-wrap`, `pre-line`, `break-spaces`, each alone) or CSS Text 4's
//!   shorthand: at most one `white-space-collapse` value and at most one
//!   `text-wrap-mode` value (`wrap`, `nowrap`), in either order. Only the
//!   collapse half matters here; a wrap mode alone sets it to `collapse`.
//!   The trim values (`discard-before`, …) are not supported by Chrome or
//!   Firefox and are invalid here too.
//! - `inherit` and `unset` are the parent's value, `initial` is `collapse`,
//!   and `revert` and `revert-layer` are the tag's default.
//!
//! Measured in Chrome 158 and Firefox (each shape, `<p style="…">a<br> </p>`,
//! drawn as two lines when the space after the `<br>` is kept): they agree on
//! every case here but one. `white-space-collapse: preserve-spaces` (and
//! `white-space: preserve-spaces`) is not supported by Chrome, which drops
//! the declaration; Firefox and the specification keep spaces with it, as
//! here.

use super::style_scan::style_declarations;

/// How an element treats whitespace, as far as the reader needs to know.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum WhiteSpace {
    /// `collapse` (`normal`, `nowrap`): ASCII whitespace collapses.
    Collapse,
    /// `preserve-breaks` (`pre-line`): spaces and tabs collapse, segment
    /// breaks do not.
    PreserveBreaks,
    /// `preserve`, `preserve-spaces`, `break-spaces` (`pre`, `pre-wrap`):
    /// all whitespace is content.
    Preserve,
}

/// A declaration's value, resolved as far as it can be without the parent.
#[derive(Clone, Copy)]
enum Value {
    Is(WhiteSpace),
    /// `inherit`, `unset`.
    Inherit,
    /// `revert`, `revert-layer`.
    Revert,
}

impl WhiteSpace {
    /// The `white-space` of an element whose parent's is `self`.
    pub(super) fn of(self, tag: &str, attributes: &[(String, String)]) -> WhiteSpace {
        let default = if matches!(tag, "pre" | "textarea" | "listing" | "xmp" | "plaintext") {
            WhiteSpace::Preserve
        } else {
            self
        };
        let mut normal = None;
        let mut important = None;
        for (_, style) in attributes
            .iter()
            .filter(|(k, _)| k.eq_ignore_ascii_case("style"))
        {
            for (name, value) in style_declarations(style) {
                let Some((value, is_important)) = declared(name, value) else {
                    continue;
                };
                if is_important {
                    important = Some(value);
                } else {
                    normal = Some(value);
                }
            }
        }
        match important.or(normal) {
            None => default,
            Some(Value::Is(ws)) => ws,
            Some(Value::Inherit) => self,
            // The UA stylesheet's value, which is the parent's for a tag it
            // does not set `white-space` on.
            Some(Value::Revert) => default,
        }
    }

    /// Whether all of `t` collapses away at a line's end.
    pub(super) fn collapses(self, t: &str) -> bool {
        match self {
            WhiteSpace::Collapse => t.chars().all(|c| c.is_ascii_whitespace()),
            WhiteSpace::PreserveBreaks => t.chars().all(|c| matches!(c, ' ' | '\t')),
            WhiteSpace::Preserve => t.is_empty(),
        }
    }
}

/// The value of one `name: value` declaration and whether it is
/// `!important`, when it is a valid `white-space` or `white-space-collapse`.
fn declared(name: &str, value: &str) -> Option<(Value, bool)> {
    let shorthand = name.eq_ignore_ascii_case("white-space");
    if !shorthand && !name.eq_ignore_ascii_case("white-space-collapse") {
        return None;
    }
    let value = strip_comments(value);
    let (value, important) = split_important(&value)?;
    let words: Vec<String> = value
        .split_ascii_whitespace()
        .map(str::to_ascii_lowercase)
        .collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let resolved = match words.as_slice() {
        [] => return None,
        ["inherit" | "unset"] => Value::Inherit,
        ["initial"] => Value::Is(WhiteSpace::Collapse),
        ["revert" | "revert-layer"] => Value::Revert,
        _ if shorthand => Value::Is(shorthand_value(&words)?),
        [one] => Value::Is(collapse_value(one)?),
        _ => return None,
    };
    Some((resolved, important))
}

/// A `white-space` value other than a global keyword.
fn shorthand_value(words: &[&str]) -> Option<WhiteSpace> {
    if let [one] = words {
        let legacy = match *one {
            "normal" | "nowrap" => Some(WhiteSpace::Collapse),
            "pre" | "pre-wrap" | "break-spaces" => Some(WhiteSpace::Preserve),
            "pre-line" => Some(WhiteSpace::PreserveBreaks),
            _ => None,
        };
        if legacy.is_some() {
            return legacy;
        }
    }
    let (mut collapse, mut wrap) = (None, false);
    for word in words {
        if matches!(*word, "wrap" | "nowrap") {
            if wrap {
                return None;
            }
            wrap = true;
        } else if collapse.is_none() {
            collapse = Some(collapse_value(word)?);
        } else {
            return None;
        }
    }
    Some(collapse.unwrap_or(WhiteSpace::Collapse))
}

/// A `white-space-collapse` keyword.
fn collapse_value(word: &str) -> Option<WhiteSpace> {
    match word {
        "collapse" => Some(WhiteSpace::Collapse),
        "preserve-breaks" => Some(WhiteSpace::PreserveBreaks),
        "preserve" | "preserve-spaces" | "break-spaces" => Some(WhiteSpace::Preserve),
        _ => None,
    }
}

/// `value` without a trailing `!important` (`!` and `important` may have
/// whitespace between them, and `important` any case), and whether it had
/// one. `None` when a `!` is anything else.
fn split_important(value: &str) -> Option<(&str, bool)> {
    let Some(bang) = value.find('!') else {
        return Some((value.trim(), false));
    };
    value[bang + 1..]
        .trim()
        .eq_ignore_ascii_case("important")
        .then(|| (value[..bang].trim(), true))
}

/// `value` with its CSS comments taken out (an unclosed one runs to the
/// end). A comment separates tokens, as whitespace does.
fn strip_comments(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        out.push(' ');
        rest = match rest[start + 2..].find("*/") {
            Some(end) => &rest[start + 2 + end + 2..],
            None => "",
        };
    }
    out.push_str(rest);
    out
}
