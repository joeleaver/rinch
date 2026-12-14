//! Escaping text so it reads back as the same text.

use super::inline::Ctx;

pub(super) fn longest_run(text: &str, ch: char) -> usize {
    let mut best = 0;
    let mut cur = 0;
    for c in text.chars() {
        if c == ch {
            cur += 1;
            best = best.max(cur);
        } else {
            cur = 0;
        }
    }
    best
}

/// `(leading whitespace, the rest, trailing whitespace)`.
pub(super) fn split_ws(t: &str) -> (&str, &str, &str) {
    let core_start = t.len() - t.trim_start().len();
    let core_end = t.trim_end().len();
    if core_end <= core_start {
        return (t, "", "");
    }
    (&t[..core_start], &t[core_start..core_end], &t[core_end..])
}

/// Escape `text` so it reads back as the same text.
pub(super) fn escape_text(text: &str, ctx: Ctx, line_start: bool) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut line_escape: Option<usize> = None;
    if line_start && ctx != Ctx::Cell {
        line_escape = line_start_escape(&chars);
    }
    let mut trailing_hash: Option<usize> = None;
    if ctx == Ctx::Heading {
        // `# Title #` drops the closing `#` run when a space precedes it.
        let n = chars.iter().rev().take_while(|c| **c == '#').count();
        if n > 0 && (n == chars.len() || chars[chars.len() - n - 1] == ' ') {
            trailing_hash = Some(chars.len() - n);
        }
    }
    let mut out = String::with_capacity(text.len() + 8);
    for (i, &c) in chars.iter().enumerate() {
        // A line break would end the line, or the block: an entity keeps it
        // in the text.
        match c {
            '\n' => {
                out.push_str("&#10;");
                continue;
            }
            '\r' => {
                out.push_str("&#13;");
                continue;
            }
            _ => {}
        }
        let prev = i.checked_sub(1).map(|p| chars[p]);
        let next = chars.get(i + 1).copied();
        let escape = match c {
            '\\' | '*' | '`' | '[' | ']' | '~' => true,
            '_' => {
                !(prev.is_some_and(char::is_alphanumeric)
                    && next.is_some_and(char::is_alphanumeric))
            }
            // Unless whitespace follows in the text: a tag, or an autolink
            // (`<a@b.c>`, and `<~~a~~@b>` across the run that follows).
            '<' => !next.is_some_and(char::is_whitespace),
            '&' => looks_like_entity(&chars[i + 1..]),
            '|' => ctx == Ctx::Cell,
            _ => Some(i) == line_escape || Some(i) == trailing_hash,
        };
        if escape {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// The index of the character to escape so a line starting with `chars` is not
/// read as a block marker (heading, quote, list item, rule, setext underline).
pub(super) fn line_start_escape(chars: &[char]) -> Option<usize> {
    let first = chars.iter().position(|c| *c != ' ' && *c != '\t')?;
    let after = |i: usize| chars.get(i).copied();
    let ends_marker = |i: usize| after(i).is_none_or(|c| c == ' ' || c == '\t');
    match chars[first] {
        '#' => {
            let n = chars[first..].iter().take_while(|c| **c == '#').count();
            (n <= 6 && ends_marker(first + n)).then_some(first)
        }
        '>' => Some(first),
        '+' => ends_marker(first + 1).then_some(first),
        c @ ('-' | '=') => {
            let rule = chars[first..]
                .iter()
                .all(|x| *x == c || *x == ' ' || *x == '\t');
            (rule || (c == '-' && ends_marker(first + 1))).then_some(first)
        }
        d if d.is_ascii_digit() => {
            let n = chars[first..]
                .iter()
                .take_while(|c| c.is_ascii_digit())
                .count();
            let delim = first + n;
            (n <= 9 && matches!(after(delim), Some('.' | ')')) && ends_marker(delim + 1))
                .then_some(delim)
        }
        _ => None,
    }
}

/// `&name;` or `&#…;` follows: an entity reference the reader would decode.
pub(super) fn looks_like_entity(rest: &[char]) -> bool {
    let body: Vec<char> = rest
        .iter()
        .take(33)
        .take_while(|c| **c != ';')
        .copied()
        .collect();
    if body.len() == rest.len().min(33) || body.is_empty() {
        return false; // no `;` close enough
    }
    let body = match body.first() {
        Some('#') => &body[1..],
        _ => &body[..],
    };
    !body.is_empty() && body.iter().all(char::is_ascii_alphanumeric)
}
