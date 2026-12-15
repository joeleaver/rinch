//! The byte-level scanning under the inline-style parser: comments, quotes,
//! brackets and unquoted `url(…)` tokens, and the top-level `;` and `:` they
//! leave.

use std::borrow::Cow;

/// Remove `/* … */` comments, which a browser does before it sees declarations
/// at all — so a comment may sit anywhere, property name included.
///
/// Each becomes a **space**, not nothing: a comment is not a token, but it
/// ends the one before it, so deleting it textually glues two tokens into one.
/// Three measured consequences of getting that wrong are in
/// `a_removed_comment_still_separates_the_tokens_it_sat_between`.
///
/// **Two places a `/*` is not a comment**, and both are destructive to get
/// wrong, because everything here is on the round trip `set_style` puts an
/// author's whole attribute through:
///
/// - **inside a string**, because `content: "/*"` is a string; and
/// - **inside an unquoted `url(…)`**, because a url-token is a *single* token
///   and CSS never looks inside one for a comment. Measured in Chrome 150:
///   `background-image: url(http://a/*b*/c.png)` keeps the `/*b*/`, and
///   stripping it resolves a **different image**. The unterminated shape is
///   worse — an unterminated comment runs to the end of the string, as CSS
///   says it does, so treating `url(http://a/*b.png); color: red` as one would
///   swallow the `color` declaration whole (#670 review, F1).
///
/// `url("…")` is not this case: that is a function taking a string, so the
/// quote machinery already covers it. A comment inside any *other* function is
/// a comment — `width: calc(10px /* x */ + 5px)` loses it, as in Chrome — so
/// this is narrower than "anything in brackets", deliberately.
///
/// The common case (no comment) borrows.
///
/// Every index cut here lands on an ASCII byte, so a multi-byte value —
/// `content: "→"` — is never split mid-character.
pub(super) fn strip_comments(css: &str) -> Cow<'_, str> {
    let ranges = comment_ranges(css);
    if ranges.is_empty() {
        return Cow::Borrowed(css);
    }
    let mut out = String::with_capacity(css.len());
    let mut keep_from = 0usize;
    for (start, end) in ranges {
        out.push_str(&css[keep_from..start]);
        // A **space**, not nothing. A comment is consumed by the tokenizer
        // and produces no token, but it still ends the token before it —
        // deleting it textually glues two tokens into one. Measured in Chrome
        // 150: `font-family: Foo/*c*/Bar` is the two-ident family
        // `"Foo Bar"`, `letter-spacing: 1/*c*/px` is invalid (not `1px`), and
        // `col/**/or: red` is not a `color` declaration at all. Deleting gave
        // rinch `FooBar`, `1px` and `color` — three different answers from
        // one missing byte.
        out.push(' ');
        keep_from = end;
    }
    out.push_str(&css[keep_from..]);
    Cow::Owned(out)
}

/// Stand in for every `/* … */` comment with ASCII spaces **of the same
/// length**, rather than removing it — so `mask_comments(css)` is always
/// exactly as long as `css`, and a byte offset found in the result names the
/// identical byte in `css` itself.
///
/// This is what [`split_declarations`](super::split_declarations) uses to recover a custom property's
/// *verbatim* value (#713): trimming the masked text finds the right
/// boundaries (a comment reads as whitespace, so a leading or trailing one
/// trims away with it) while the byte range those boundaries describe can be
/// sliced straight out of the untouched original, comments and all. It is
/// deliberately not used for an ordinary property's value — there, a comment
/// is a space (one, not its own length), which is [`strip_comments`]'s job
/// and must stay that way or `a_removed_comment_still_separates_the_tokens_
/// it_sat_between` fails.
///
/// Same quote- and `url(…)`-awareness as `strip_comments` (shared via
/// [`comment_ranges`]), and the common case (no comment) borrows.
pub(super) fn mask_comments(css: &str) -> Cow<'_, str> {
    let ranges = comment_ranges(css);
    if ranges.is_empty() {
        return Cow::Borrowed(css);
    }
    let mut out = String::with_capacity(css.len());
    let mut keep_from = 0usize;
    for (start, end) in ranges {
        out.push_str(&css[keep_from..start]);
        for _ in start..end {
            out.push(' ');
        }
        keep_from = end;
    }
    out.push_str(&css[keep_from..]);
    Cow::Owned(out)
}

/// The byte ranges `[start, end)` of every top-level `/* … */` comment in
/// `css` — quote- and unquoted-`url(…)`-aware, same as `strip_comments`'s own
/// scan (this is that scan, with the ranges collected instead of written to
/// an output string). `end` is one past the closing `*/`, or `css.len()` for
/// an unterminated comment — CSS's own rule, that such a comment runs to the
/// end of the input.
///
/// Every `start`/`end` lands on an ASCII byte (`/`, `*`), so slicing `css` at
/// one is never a multi-byte split.
pub(super) fn comment_ranges(css: &str) -> Vec<(usize, usize)> {
    if !css.contains("/*") {
        return Vec::new();
    }
    let bytes = css.as_bytes();
    let mut ranges = Vec::new();
    let mut quote: Option<u8> = None;
    let mut escaped = false;
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        // A url-token is one token: every byte of it is kept, `/*` included.
        if let Some(end) = unquoted_url_end(bytes, i) {
            i = end;
            continue;
        }
        match b {
            b'"' | b'\'' => {
                quote = Some(b);
                i += 1;
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                let start = i;
                let mut j = i + 2;
                while j + 1 < bytes.len() && !(bytes[j] == b'*' && bytes[j + 1] == b'/') {
                    j += 1;
                }
                let end = if j + 1 < bytes.len() {
                    j + 2
                } else {
                    bytes.len()
                };
                ranges.push((start, end));
                i = end;
            }
            _ => i += 1,
        }
    }
    ranges
}

/// If an **unquoted** `url(` token starts at `i`, the index just past its
/// closing `)` — or the end of the input when it has none, which is what CSS's
/// bad-url-token does.
///
/// `None` for everything else, including `url("…")`: that is a function token
/// taking a string, and the caller's quote handling already covers it.
///
/// The returned index is always a UTF-8 boundary: it is either one past an
/// ASCII `)` or the end of the slice. The `\` skip may *step* onto a
/// continuation byte, which matches neither arm and is simply stepped over.
fn unquoted_url_end(bytes: &[u8], i: usize) -> Option<usize> {
    if !bytes.get(i..i + 4)?.eq_ignore_ascii_case(b"url(") {
        return None;
    }
    // `myurl(` is not a url token — the `url` has to start the identifier.
    if i > 0
        && matches!(
            bytes[i - 1],
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'\\'
        )
    {
        return None;
    }
    let mut j = i + 4;
    while j < bytes.len() && bytes[j].is_ascii_whitespace() {
        j += 1;
    }
    if matches!(bytes.get(j), Some(b'"') | Some(b'\'')) {
        return None;
    }
    while j < bytes.len() {
        match bytes[j] {
            b'\\' => j += 2,
            b')' => return Some(j + 1),
            _ => j += 1,
        }
    }
    Some(bytes.len())
}

/// Where the top-level separators are, honouring quotes and brackets.
///
/// `depth` counts `(`/`[`/`{`; CSS has no nesting inside a declaration value
/// beyond those, and an unbalanced closer simply saturates at zero rather than
/// going negative, so a malformed value degrades to "one declaration" instead
/// of panicking. Comments are gone before this runs.
pub(super) struct Scanner {
    depth: u32,
    quote: Option<u8>,
    escaped: bool,
}

impl Scanner {
    pub(super) fn new() -> Self {
        Self {
            depth: 0,
            quote: None,
            escaped: false,
        }
    }

    /// Feed one byte; answer whether it is a *top-level* byte, i.e. one a
    /// separator search may act on.
    ///
    /// A `\` escapes the byte after it **everywhere**, not only inside a
    /// string. CSS says so, and it is also the rule
    /// [`unquoted_url_end`] already applies: without it the two disagree about
    /// one string, which is the defect class this module exists to remove.
    /// `url(http://a/x\)y;z.png)` is one url-token, so its `;` is not a
    /// separator — measured in Chrome 150, whose `background-image` reads back
    /// `url("http://a/x)y;z.png")`, the `color: red` after it intact.
    pub(super) fn step(&mut self, bytes: &[u8], i: usize) -> bool {
        let b = bytes[i];
        if self.escaped {
            self.escaped = false;
            return false;
        }
        if b == b'\\' {
            self.escaped = true;
            return false;
        }
        if let Some(q) = self.quote {
            if b == q {
                self.quote = None;
            }
            return false;
        }
        match b {
            b'"' | b'\'' => {
                self.quote = Some(b);
                false
            }
            b'(' | b'[' | b'{' => {
                self.depth += 1;
                false
            }
            b')' | b']' | b'}' => {
                self.depth = self.depth.saturating_sub(1);
                false
            }
            _ => self.depth == 0,
        }
    }
}

pub(super) fn split_top_level(css: &str) -> Vec<&str> {
    let bytes = css.as_bytes();
    let mut scanner = Scanner::new();
    let mut parts = Vec::new();
    let mut start = 0usize;
    for i in 0..bytes.len() {
        if scanner.step(bytes, i) && bytes[i] == b';' {
            parts.push(&css[start..i]);
            start = i + 1;
        }
    }
    parts.push(&css[start..]);
    parts
}

pub(super) fn top_level_colon(part: &str) -> Option<usize> {
    let bytes = part.as_bytes();
    let mut scanner = Scanner::new();
    (0..bytes.len()).find(|&i| scanner.step(bytes, i) && bytes[i] == b':')
}
