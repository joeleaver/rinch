//! Parsing the values of the carried properties: the text-stroke width and
//! its `calc()`, the stroke shorthand, `background-clip` lists, `text-indent`
//! keywords and the legacy box keywords.

use std::borrow::Cow;

/// A `-webkit-text-stroke-width` in CSS px: a non-negative `px`, `em` (of
/// `font_size`), `rem` (of 16px), `pt`, `pc`, `in`, `cm`, `mm`, `q` length,
/// a bare `0`, `thin` / `medium` / `thick` (1, 3 and 5 px, as Chrome
/// computes them), or a `calc()` of lengths and numbers (#2870), clamped at
/// `0` as Chrome clamps it. `None` for anything else (a negative length, a
/// percentage).
pub(crate) fn parse_stroke_width(v: &str, font_size: f32) -> Option<f32> {
    let v = v.trim();
    let keyword = |k: &str| v.eq_ignore_ascii_case(k);
    if keyword("thin") {
        return Some(1.0);
    }
    if keyword("medium") {
        return Some(3.0);
    }
    if keyword("thick") {
        return Some(5.0);
    }
    if is_calc(v) {
        return match parse_length_percentage(v, font_size)? {
            (px, 0.0) => Some(px.max(0.0)),
            _ => None,
        };
    }
    parse_length_percentage(v, font_size)
        .filter(|&(px, pct)| pct == 0.0 && px >= 0.0)
        .map(|(px, _)| px)
}

pub(super) fn is_calc(v: &str) -> bool {
    v.len() > 5 && v[..5].eq_ignore_ascii_case("calc(")
}

/// A length, a percentage or a `calc()` of them (and of numbers, `*` and
/// `/`), as `(px, fraction)`: the length in CSS px (`em` of `font_size`,
/// `rem` of 16px) plus a fraction of the basis. A bare `0` is a length.
/// `None` for anything else, a `calc()` that multiplies two lengths among it.
pub(crate) fn parse_length_percentage(v: &str, font_size: f32) -> Option<(f32, f32)> {
    let mut calc = Calc {
        s: v.trim().as_bytes(),
        i: 0,
        font_size,
    };
    let t = calc.term()?;
    calc.ws();
    (calc.i == calc.s.len() && !t.number).then_some((t.px, t.pct))
}

/// A `calc()` term: `px + pct × basis`, or a plain `number`.
#[derive(Clone, Copy)]
pub(super) struct Term {
    px: f32,
    pct: f32,
    number: bool,
}

/// A recursive-descent reader of a length, a percentage or a `calc()`.
pub(super) struct Calc<'a> {
    s: &'a [u8],
    i: usize,
    font_size: f32,
}

impl Calc<'_> {
    fn ws(&mut self) {
        while self.s.get(self.i).is_some_and(u8::is_ascii_whitespace) {
            self.i += 1;
        }
    }

    /// One value: a dimension, a percentage, a number, or a bracketed sum.
    fn term(&mut self) -> Option<Term> {
        self.ws();
        let rest = &self.s[self.i..];
        if rest.len() >= 5 && rest[..5].eq_ignore_ascii_case(b"calc(") {
            self.i += 5;
            return self.bracketed();
        }
        if rest.first() == Some(&b'(') {
            self.i += 1;
            return self.bracketed();
        }
        let start = self.i;
        let mut end = start;
        if matches!(self.s.get(end), Some(b'+' | b'-')) {
            end += 1;
        }
        while self
            .s
            .get(end)
            .is_some_and(|c| c.is_ascii_digit() || *c == b'.')
        {
            end += 1;
        }
        // An exponent (`1e2`), not a unit starting with `e` (`2em`).
        if matches!(self.s.get(end), Some(b'e' | b'E'))
            && self.s.get(end + 1).is_some_and(u8::is_ascii_digit)
        {
            end += 1;
            while self.s.get(end).is_some_and(u8::is_ascii_digit) {
                end += 1;
            }
        }
        let n: f32 = std::str::from_utf8(&self.s[start..end])
            .ok()?
            .parse()
            .ok()
            .filter(|n: &f32| n.is_finite())?;
        let unit_start = end;
        while self
            .s
            .get(end)
            .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'%')
        {
            end += 1;
        }
        self.i = end;
        let unit = std::str::from_utf8(&self.s[unit_start..end])
            .ok()?
            .to_ascii_lowercase();
        let length = |px: f32| Term {
            px,
            pct: 0.0,
            number: false,
        };
        Some(match unit.as_str() {
            "" => Term {
                px: n,
                pct: 0.0,
                // A bare `0` is a length.
                number: n != 0.0 || self.depth_is_calc(),
            },
            "%" => Term {
                px: 0.0,
                pct: n / 100.0,
                number: false,
            },
            "px" => length(n),
            "em" => length(n * self.font_size),
            "rem" => length(n * 16.0),
            "pt" => length(n * 96.0 / 72.0),
            "pc" => length(n * 16.0),
            "in" => length(n * 96.0),
            "cm" => length(n * 96.0 / 2.54),
            "mm" => length(n * 96.0 / 25.4),
            "q" => length(n * 96.0 / 101.6),
            _ => return None,
        })
    }

    /// Inside a `calc()` (or a bracket in one), where a bare `0` is a number.
    fn depth_is_calc(&self) -> bool {
        self.s[..self.i].contains(&b'(')
    }

    /// A sum up to its closing `)`.
    fn bracketed(&mut self) -> Option<Term> {
        let t = self.sum()?;
        self.ws();
        (self.s.get(self.i) == Some(&b')')).then(|| self.i += 1)?;
        Some(t)
    }

    /// Products joined by ` + ` and ` - ` (white space around both).
    fn sum(&mut self) -> Option<Term> {
        let mut acc = self.product()?;
        loop {
            let before = self.i;
            self.ws();
            let op = self.s.get(self.i).copied();
            if !matches!(op, Some(b'+' | b'-'))
                || self.i == before
                || !self.s.get(self.i + 1).is_some_and(u8::is_ascii_whitespace)
            {
                self.i = before;
                return Some(acc);
            }
            self.i += 1;
            let rhs = self.product()?;
            if rhs.number != acc.number {
                return None;
            }
            let sign = if op == Some(b'-') { -1.0 } else { 1.0 };
            acc.px += sign * rhs.px;
            acc.pct += sign * rhs.pct;
        }
    }

    /// Terms joined by `*` and `/`; one side of each is a number.
    fn product(&mut self) -> Option<Term> {
        let mut acc = self.term()?;
        loop {
            let before = self.i;
            self.ws();
            let op = self.s.get(self.i).copied();
            if !matches!(op, Some(b'*' | b'/')) {
                self.i = before;
                return Some(acc);
            }
            self.i += 1;
            let rhs = self.term()?;
            match op {
                Some(b'*') if rhs.number => {
                    acc.px *= rhs.px;
                    acc.pct *= rhs.px;
                }
                Some(b'*') if acc.number => {
                    let k = acc.px;
                    acc = Term {
                        px: rhs.px * k,
                        pct: rhs.pct * k,
                        number: false,
                    };
                }
                Some(b'/') if rhs.number && rhs.px != 0.0 => {
                    acc.px /= rhs.px;
                    acc.pct /= rhs.px;
                }
                _ => return None,
            }
        }
    }
}

/// What a `-webkit-text-stroke` shorthand holding a `var()` is carried
/// behind, in both `--rinch-text-stroke-width` and `--rinch-text-stroke-color`
/// (#2820): the cascade substitutes the `var()`s, and [`stroke_half`] splits
/// the result. No longhand value starts with it.
pub(super) const STROKE_SHORTHAND: &str = "/";

/// What a `text-indent` holding a `var()` is carried behind in
/// `--rinch-text-indent` (#2870), as [`STROKE_SHORTHAND`] is for the stroke.
pub(crate) const VAR_MARKER: &str = STROKE_SHORTHAND;

/// The `-webkit-text-stroke-width` (`width`) or `-webkit-text-stroke-color`
/// half of a computed `--rinch-text-stroke-*` value: the value itself when a
/// longhand declared it, and the matching half of the substituted shorthand
/// when [`STROKE_SHORTHAND`] leads it (#2820). `None` when the substituted
/// shorthand is no `-webkit-text-stroke` value, which Chrome treats as
/// invalid at computed-value time, or a CSS-wide keyword that inherits.
///
/// A `var()` fallback can substitute a CSS-wide keyword (`var(--x,
/// initial)`), and Chrome then applies the keyword (#2870): `initial` is the
/// initial `0` and `currentcolor`; the rest inherit (both properties are
/// inherited, and an author `revert` has no user-agent value to revert to).
pub(crate) fn stroke_half(v: &str, width: bool) -> Option<Cow<'_, str>> {
    let Some(shorthand) = v.strip_prefix(STROKE_SHORTHAND) else {
        return Some(Cow::Borrowed(v));
    };
    let shorthand = shorthand.trim();
    if shorthand.eq_ignore_ascii_case("initial") {
        return Some(Cow::Borrowed(if width { "0" } else { "currentcolor" }));
    }
    if is_wide_keyword(shorthand) {
        return None;
    }
    let (w, c) = split_text_stroke(shorthand)?;
    Some(Cow::Owned(if width { w } else { c }))
}

/// The `-webkit-text-stroke` shorthand split into its width and colour, in
/// either order, each optional (an omitted one is its initial value, `0` and
/// `currentcolor`). `None` when it is not such a value. A CSS-wide keyword is
/// both halves.
pub(super) fn split_text_stroke(v: &str) -> Option<(String, String)> {
    if is_wide_keyword(v) {
        return Some((v.to_string(), v.to_string()));
    }
    let words = top_level_words(v);
    let (mut width, mut color) = (None::<&str>, None::<&str>);
    for w in words {
        if width.is_none() && parse_stroke_width(w, 16.0).is_some() {
            width = Some(w);
        } else if color.is_none()
            && crate::layout::parse_color_with_current(w, peniko::Color::BLACK).is_some()
        {
            color = Some(w);
        } else {
            return None;
        }
    }
    if width.is_none() && color.is_none() {
        return None;
    }
    Some((
        width.unwrap_or("0").to_string(),
        color.unwrap_or("currentcolor").to_string(),
    ))
}

/// `v`'s top-level words: white space inside brackets (`rgb(0 0 0)`) does not
/// split.
pub(super) fn top_level_words(v: &str) -> Vec<&str> {
    let (mut depth, mut start) = (0i32, None::<usize>);
    let mut words: Vec<&str> = Vec::new();
    for (i, c) in v.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        if c.is_whitespace() && depth <= 0 {
            if let Some(b) = start.take() {
                words.push(&v[b..i]);
            }
        } else if start.is_none() {
            start = Some(i);
        }
    }
    if let Some(b) = start {
        words.push(&v[b..]);
    }
    words
}

/// A `background-clip` list as `background_clip_text` holds it: one entry a
/// layer, `true` for `text`. `None` when no entry is `text` (Stylo keeps such
/// a declaration itself) or an entry is no `background-clip` value.
pub(crate) fn parse_background_clip_text(v: &str) -> Option<Vec<bool>> {
    let mut out = Vec::new();
    for entry in v.split(',') {
        let e = entry.trim();
        if e.eq_ignore_ascii_case("text") {
            out.push(true);
        } else if ["border-box", "padding-box", "content-box"]
            .iter()
            .any(|k| e.eq_ignore_ascii_case(k))
        {
            out.push(false);
        } else {
            return None;
        }
    }
    out.contains(&true).then_some(out)
}

/// A `text-indent` value split into what Stylo's servo build parses (the
/// length or percentage) and its `hanging` and `each-line` keywords, as
/// `--rinch-text-indent` carries them (`none` for neither); `None` when it is
/// not a value Chrome takes (no length, or a keyword twice). A CSS-wide
/// keyword is both halves.
pub(crate) fn split_text_indent(v: &str) -> Option<(String, String)> {
    if is_wide_keyword(v) {
        return Some((v.to_string(), v.to_string()));
    }
    let mut length: Vec<&str> = Vec::new();
    let (mut hanging, mut each_line) = (false, false);
    // Top-level words: a `calc( … )` is one.
    let (mut depth, mut start) = (0i32, None::<usize>);
    let mut words: Vec<&str> = Vec::new();
    for (i, c) in v.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        if c.is_whitespace() && depth <= 0 {
            if let Some(b) = start.take() {
                words.push(&v[b..i]);
            }
        } else if start.is_none() {
            start = Some(i);
        }
    }
    if let Some(b) = start {
        words.push(&v[b..]);
    }
    for w in words {
        if w.eq_ignore_ascii_case("hanging") {
            if hanging {
                return None;
            }
            hanging = true;
        } else if w.eq_ignore_ascii_case("each-line") {
            if each_line {
                return None;
            }
            each_line = true;
        } else {
            length.push(w);
        }
    }
    if length.is_empty() {
        return None;
    }
    let keywords = match (hanging, each_line) {
        (false, false) => "none",
        (true, false) => "hanging",
        (false, true) => "each-line",
        (true, true) => "hanging each-line",
    };
    Some((length.join(" "), keywords.to_string()))
}

pub(crate) fn is_wide_keyword(v: &str) -> bool {
    ["inherit", "initial", "unset", "revert", "revert-layer"]
        .iter()
        .any(|k| v.eq_ignore_ascii_case(k))
}

pub(super) fn parse_flex(v: &str) -> Option<f32> {
    v.parse::<f32>().ok().filter(|f| f.is_finite() && *f >= 0.0)
}

/// A `-webkit-box-pack` value: `start`, `end`, `center` or `justify`.
pub(super) fn parse_pack(v: &str) -> Option<crate::computed_style::WebkitBoxPack> {
    use crate::computed_style::WebkitBoxPack as P;
    [
        ("start", P::Start),
        ("end", P::End),
        ("center", P::Center),
        ("justify", P::Justify),
    ]
    .into_iter()
    .find_map(|(k, p)| v.eq_ignore_ascii_case(k).then_some(p))
}

/// A `-webkit-box-align` value: `stretch`, `start`, `end`, `center` or
/// `baseline`.
pub(super) fn parse_align(v: &str) -> Option<crate::computed_style::WebkitBoxAlign> {
    use crate::computed_style::WebkitBoxAlign as A;
    [
        ("stretch", A::Stretch),
        ("start", A::Start),
        ("end", A::End),
        ("center", A::Center),
        ("baseline", A::Baseline),
    ]
    .into_iter()
    .find_map(|(k, a)| v.eq_ignore_ascii_case(k).then_some(a))
}

/// A `-webkit-box-direction` value: `true` for `reverse`, `false` for
/// `normal`.
pub(super) fn parse_direction(v: &str) -> Option<bool> {
    if v.eq_ignore_ascii_case("reverse") {
        Some(true)
    } else if v.eq_ignore_ascii_case("normal") {
        Some(false)
    } else {
        None
    }
}
