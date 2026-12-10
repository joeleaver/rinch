//! The SVG `transform` attribute as a presentational hint (#3308, part 3).
//!
//! The attribute is the `transform` property's presentation attribute (SVG 2
//! §8.5), so it is a declaration of the element's cascade beneath every rule
//! and the `style` attribute. Its grammar is SVG 1.1's, not CSS's: unitless
//! lengths and angles (`translate(10 5)`, `rotate(45)`), a three-argument
//! `rotate(a cx cy)`, numbers separated by white space, one comma or nothing
//! (`translate(10-5)`), and functions separated the same way. Stylo parses
//! CSS's grammar alone (with unitless lengths allowed, a unitless angle is
//! still an error), so [`css`] parses the attribute here and writes the same
//! list in CSS's: each length in `px` (a user unit is a CSS px in the
//! element's user space), each angle in `deg`, `rotate(a cx cy)` as the
//! `translate rotate translate` it stands for. The functions stay
//! functions, not one matrix, so a transition from the attribute's
//! `rotate(0)` to a rule's `rotate(90deg)` interpolates the angle, as in
//! Chrome. An attribute any of whose list does not parse is ignored whole,
//! as Chrome ignores it.
//!
//! In a `style` attribute or a stylesheet the CSS grammar applies, as in a
//! browser: `transform: rotate(45)` there is invalid and dropped.

use std::fmt::Write;

/// One function of an SVG `transform` list, in user units and degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum SvgTransformFn {
    Matrix([f64; 6]),
    Translate(f64, f64),
    Scale(f64, f64),
    /// An angle in degrees about a point.
    Rotate(f64, f64, f64),
    SkewX(f64),
    SkewY(f64),
}

/// Parse an SVG `transform` attribute: a list of `matrix(a b c d e f)`,
/// `translate(x [y])`, `scale(x [y])`, `rotate(a [cx cy])`, `skewX(a)` and
/// `skewY(a)` (angles in degrees), separated by whitespace and/or a comma,
/// applied right to left. Arguments are SVG numbers separated by whitespace
/// and/or one comma, or by nothing where the next one starts with a sign or a
/// second `.` (`translate(10-5)`). `None` when any of it does not parse,
/// which makes the whole attribute ignored, as in Chrome.
pub(crate) fn parse_svg_transform(s: &str) -> Option<Vec<SvgTransformFn>> {
    let mut out = Vec::new();
    let mut rest = s.trim_start_matches(|c: char| c.is_ascii_whitespace());
    while !rest.is_empty() {
        let name_len = rest
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(rest.len());
        let name = &rest[..name_len];
        rest = rest[name_len..]
            .trim_start_matches(|c: char| c.is_ascii_whitespace())
            .strip_prefix('(')?;
        let mut args = [0.0f64; 6];
        let mut count = 0;
        loop {
            rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace());
            if let Some(r) = rest.strip_prefix(')') {
                rest = r;
                break;
            }
            if count > 0
                && let Some(r) = rest.strip_prefix(',')
            {
                rest = r.trim_start_matches(|c: char| c.is_ascii_whitespace());
            }
            if count == args.len() {
                return None;
            }
            let (v, r) = parse_svg_number(rest)?;
            args[count] = v;
            count += 1;
            rest = r;
        }
        out.push(match (name, &args[..count]) {
            ("matrix", &[a, b, c, d, e, f]) => SvgTransformFn::Matrix([a, b, c, d, e, f]),
            ("translate", &[tx]) => SvgTransformFn::Translate(tx, 0.0),
            ("translate", &[tx, ty]) => SvgTransformFn::Translate(tx, ty),
            ("scale", &[s]) => SvgTransformFn::Scale(s, s),
            ("scale", &[sx, sy]) => SvgTransformFn::Scale(sx, sy),
            ("rotate", &[deg]) => SvgTransformFn::Rotate(deg, 0.0, 0.0),
            ("rotate", &[deg, cx, cy]) => SvgTransformFn::Rotate(deg, cx, cy),
            ("skewX", &[deg]) => SvgTransformFn::SkewX(deg),
            ("skewY", &[deg]) => SvgTransformFn::SkewY(deg),
            _ => return None,
        });
        // Between two functions: optional whitespace and one optional comma.
        let trimmed = rest.trim_start_matches(|c: char| c.is_ascii_whitespace());
        rest = match trimmed.strip_prefix(',') {
            Some(r) => {
                let r = r.trim_start_matches(|c: char| c.is_ascii_whitespace());
                // A trailing comma is not a list.
                if r.is_empty() {
                    return None;
                }
                r
            }
            None => trimmed,
        };
    }
    Some(out)
}

/// The SVG `transform` attribute `value` as the CSS `transform` value it
/// stands for (see the module doc): `none` for an empty list, `None` when
/// it does not parse or holds a number CSS cannot write (an infinity from
/// `1e999`).
pub(crate) fn css(value: &str) -> Option<String> {
    let list = parse_svg_transform(value)?;
    if list.is_empty() {
        return Some("none".to_owned());
    }
    let finite = |v: &[f64]| v.iter().all(|v| v.is_finite());
    let mut out = String::new();
    for f in list {
        if !out.is_empty() {
            out.push(' ');
        }
        // `{}` writes an `f64` in the shortest form that reads back as the
        // same number, never with an exponent, which CSS takes as written.
        let w = &mut out;
        match f {
            SvgTransformFn::Matrix(m) if finite(&m) => {
                let [a, b, c, d, e, f] = m;
                write!(w, "matrix({a}, {b}, {c}, {d}, {e}, {f})")
            }
            SvgTransformFn::Translate(x, y) if finite(&[x, y]) => {
                write!(w, "translate({x}px, {y}px)")
            }
            SvgTransformFn::Scale(x, y) if finite(&[x, y]) => write!(w, "scale({x}, {y})"),
            SvgTransformFn::Rotate(a, x, y) if x == 0.0 && y == 0.0 && a.is_finite() => {
                write!(w, "rotate({a}deg)")
            }
            // `rotate(a cx cy)` is `translate(cx, cy) rotate(a)
            // translate(-cx, -cy)` (SVG 1.1 §7.6).
            SvgTransformFn::Rotate(a, x, y) if finite(&[a, x, y]) => write!(
                w,
                "translate({x}px, {y}px) rotate({a}deg) translate({}px, {}px)",
                -x, -y
            ),
            SvgTransformFn::SkewX(a) if a.is_finite() => write!(w, "skewX({a}deg)"),
            SvgTransformFn::SkewY(a) if a.is_finite() => write!(w, "skewY({a}deg)"),
            _ => return None,
        }
        .ok()?;
    }
    Some(out)
}

/// One SVG number at the start of `s` (`-1`, `.5`, `1e-3`, `+2.`), and the
/// rest of `s` after it. A second `.` or a sign ends it (`1.5.5` is `1.5`,
/// `.5`); an `e` not followed by digits is not part of it.
pub(crate) fn parse_svg_number(s: &str) -> Option<(f64, &str)> {
    let b = s.as_bytes();
    let mut i = 0;
    if matches!(b.first(), Some(b'+' | b'-')) {
        i += 1;
    }
    let int_start = i;
    while b.get(i).is_some_and(u8::is_ascii_digit) {
        i += 1;
    }
    let mut digits = i - int_start;
    if b.get(i) == Some(&b'.') {
        let frac_start = i + 1;
        let mut j = frac_start;
        while b.get(j).is_some_and(u8::is_ascii_digit) {
            j += 1;
        }
        digits += j - frac_start;
        if digits > 0 {
            i = j;
        }
    }
    if digits == 0 {
        return None;
    }
    if matches!(b.get(i), Some(b'e' | b'E')) {
        let mut j = i + 1;
        if matches!(b.get(j), Some(b'+' | b'-')) {
            j += 1;
        }
        let exp_start = j;
        while b.get(j).is_some_and(u8::is_ascii_digit) {
            j += 1;
        }
        if j > exp_start {
            i = j;
        }
    }
    let v: f64 = s[..i].parse().ok()?;
    Some((v, &s[i..]))
}

#[cfg(test)]
#[path = "transform_tests.rs"]
mod tests;
