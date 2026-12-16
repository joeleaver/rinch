//! An SVG file's bytes before and around the parsers: sniffing a source and
//! its bytes, the strict doctype prescan, the sanitized text usvg is given,
//! and the panic guard around usvg and resvg.

use std::collections::HashMap;

use resvg::usvg;

use super::{MAX_DEPTH, MAX_ENTITY_EXPANSION};

/// The length of the markup construct at the start of `s` that is not an
/// element — `<?…?>`, `<!--…-->`, `<![CDATA[…]]>` or a `<!DOCTYPE …>` with
/// its quoted strings and internal subset — or `None` if `s` does not start
/// with one or it never ends.
fn skip_non_element(s: &[u8]) -> Option<usize> {
    let past = |from: usize, end: &[u8]| {
        s.get(from..)?
            .windows(end.len())
            .position(|w| w == end)
            .map(|i| from + i + end.len())
    };
    if s.starts_with(b"<?") {
        past(2, b"?>")
    } else if s.starts_with(b"<!--") {
        past(4, b"-->")
    } else if s.starts_with(b"<![CDATA[") {
        past(9, b"]]>")
    } else if s.starts_with(b"<!") {
        // A declaration: `>` ends it outside quotes and outside `[…]`, whose
        // own comments and quoted strings may hold either.
        let mut i = 2;
        let mut subset = false;
        while i < s.len() {
            match s[i] {
                q @ (b'"' | b'\'') => i += s[i + 1..].iter().position(|&b| b == q)? + 2,
                b'<' if subset && s[i..].starts_with(b"<!--") => i = past(i + 4, b"-->")?,
                b'<' if subset && s[i..].starts_with(b"<?") => i = past(i + 2, b"?>")?,
                b'[' if !subset => {
                    subset = true;
                    i += 1;
                }
                b']' if subset => {
                    subset = false;
                    i += 1;
                }
                b'>' if !subset => return Some(i + 1),
                _ => i += 1,
            }
        }
        None
    } else {
        None
    }
}

/// Whether `bytes` are an SVG document: after a byte-order mark, white space,
/// an XML declaration, comments and a doctype (its internal subset
/// included), the first element is `svg` (or a prefixed `x:svg`).
pub fn sniff_svg(bytes: &[u8]) -> bool {
    let mut s = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    loop {
        let start = s
            .iter()
            .position(|b| !b.is_ascii_whitespace())
            .unwrap_or(s.len());
        s = &s[start..];
        if !s.starts_with(b"<!") && !s.starts_with(b"<?") {
            break;
        }
        match skip_non_element(s) {
            Some(n) => s = &s[n..],
            None => return false,
        }
    }
    let Some(rest) = s.strip_prefix(b"<") else {
        return false;
    };
    let name_end = rest
        .iter()
        .position(|&b| b.is_ascii_whitespace() || b == b'>' || b == b'/')
        .unwrap_or(rest.len());
    let name = &rest[..name_end];
    let local = name.rsplit(|&b| b == b':').next().unwrap_or(name);
    local == b"svg" && name_end < rest.len()
}

/// Read an SVG file's bytes before any parser does (see the module doc):
/// element nesting at most [`MAX_DEPTH`], an internal DTD with flat internal
/// entities only, and their references expanding to at most
/// [`MAX_ENTITY_EXPANSION`] bytes. A loop over the bytes, with no recursion.
pub fn prescan(bytes: &[u8]) -> Result<(), String> {
    let mut entities: HashMap<&[u8], usize> = HashMap::new();
    let mut expanded = 0usize;
    let mut depth = 0usize;
    let mut i = 0;
    // Entity references in a run of text or a tag's attribute values.
    let mut count_refs = |run: &[u8], entities: &HashMap<&[u8], usize>| -> Result<(), String> {
        if entities.is_empty() {
            return Ok(());
        }
        let mut at = 0;
        while let Some(amp) = run[at..].iter().position(|&b| b == b'&') {
            let start = at + amp + 1;
            let Some(semi) = run[start..].iter().position(|&b| b == b';') else {
                break;
            };
            if let Some(len) = entities.get(&run[start..start + semi]) {
                expanded += len;
                if expanded > MAX_ENTITY_EXPANSION {
                    return Err(format!(
                        "SVG refused: its entities expand past {MAX_ENTITY_EXPANSION} bytes"
                    ));
                }
            }
            at = start + semi + 1;
        }
        Ok(())
    };
    while i < bytes.len() {
        let Some(lt) = bytes[i..].iter().position(|&b| b == b'<') else {
            count_refs(&bytes[i..], &entities)?;
            break;
        };
        count_refs(&bytes[i..i + lt], &entities)?;
        i += lt;
        let s = &bytes[i..];
        if s.len() >= 9 && s[..9].eq_ignore_ascii_case(b"<!DOCTYPE") {
            i += read_doctype(s, &mut entities)?;
        } else if s.starts_with(b"<!") || s.starts_with(b"<?") {
            i += skip_non_element(s).ok_or("SVG refused: unterminated markup")?;
        } else {
            // A tag: to its `>`, outside quoted attribute values.
            let mut j = 1;
            let mut quote = None;
            while j < s.len() {
                match (quote, s[j]) {
                    (None, q @ (b'"' | b'\'')) => quote = Some(q),
                    (Some(q), b) if b == q => quote = None,
                    (None, b'>') => break,
                    _ => {}
                }
                j += 1;
            }
            if j >= s.len() {
                break; // Unterminated: the parser reports it.
            }
            count_refs(&s[..j], &entities)?;
            if s.starts_with(b"</") {
                depth = depth.saturating_sub(1);
            } else if s[j - 1] != b'/' {
                depth += 1;
                if depth > MAX_DEPTH {
                    return Err(format!(
                        "SVG refused: elements nested more than {MAX_DEPTH} deep"
                    ));
                }
            }
            i += j + 1;
        }
    }
    Ok(())
}

/// Read a `<!DOCTYPE …>` at the start of `s` strictly, returning its length
/// and its entities (name → value length) in `entities`. Its internal subset
/// may hold only what Illustrator writes: `<!ENTITY name "value">`, a flat
/// value (no `&`, `%` or `<`), each name declared once. Anything else in it
/// — a parameter or external entity, a duplicate, a processing instruction,
/// a comment, an `<!ELEMENT>` or `<!ATTLIST>` — refuses the file. (Review of
/// #2125: a lenient reader was tricked twice, by a duplicate declaration —
/// roxmltree keeps the first, a map the last — and by a `]>` inside a
/// processing instruction ending the subset early for it but not for
/// roxmltree; a strict grammar leaves no reading of the subset but one.)
fn read_doctype<'a>(s: &'a [u8], entities: &mut HashMap<&'a [u8], usize>) -> Result<usize, String> {
    let refuse = |why: &str| Err(format!("SVG refused: its DTD {why}"));
    let mut i = 9;
    // The name and an external id: words and quoted strings, up to `[` or
    // `>`.
    loop {
        match s.get(i) {
            None => return refuse("is unterminated"),
            Some(b'>') => return Ok(i + 1),
            Some(b'[') => break,
            Some(&q @ (b'"' | b'\'')) => {
                let Some(end) = s[i + 1..].iter().position(|&b| b == q) else {
                    return refuse("is unterminated");
                };
                i += end + 2;
            }
            Some(b'<' | b'&' | b'%') => return refuse("is malformed"),
            Some(_) => i += 1,
        }
    }
    i += 1;
    let is_name = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':');
    loop {
        while s.get(i).is_some_and(|b| b.is_ascii_whitespace()) {
            i += 1;
        }
        if s.get(i) == Some(&b']') {
            i += 1;
            while s.get(i).is_some_and(|b| b.is_ascii_whitespace()) {
                i += 1;
            }
            return if s.get(i) == Some(&b'>') {
                Ok(i + 1)
            } else {
                refuse("is malformed after its internal subset")
            };
        }
        if !s[i..].starts_with(b"<!ENTITY") {
            return refuse("holds something other than flat entities");
        }
        i += 8;
        let ws = s[i..]
            .iter()
            .take_while(|b| b.is_ascii_whitespace())
            .count();
        let name_len = s[i + ws..].iter().take_while(|&&b| is_name(b)).count();
        if ws == 0 || name_len == 0 {
            return refuse("declares a parameter entity or an unnamed one");
        }
        let name = &s[i + ws..i + ws + name_len];
        i += ws + name_len;
        let ws = s[i..]
            .iter()
            .take_while(|b| b.is_ascii_whitespace())
            .count();
        i += ws;
        let Some(&q @ (b'"' | b'\'')) = s.get(i).filter(|_| ws > 0) else {
            return refuse("declares an external entity");
        };
        let Some(end) = s[i + 1..].iter().position(|&b| b == q) else {
            return refuse("is unterminated");
        };
        let value = &s[i + 1..i + 1 + end];
        if value.iter().any(|b| matches!(b, b'&' | b'%' | b'<')) {
            return refuse("has an entity that refers to another");
        }
        if entities.insert(name, value.len()).is_some() {
            return refuse("declares an entity twice");
        }
        i += end + 2;
        while s.get(i).is_some_and(|b| b.is_ascii_whitespace()) {
            i += 1;
        }
        if s.get(i) != Some(&b'>') {
            return refuse("is malformed");
        }
        i += 1;
    }
}

/// The document usvg is given for an SVG file's bytes (a test's view of
/// `svg_sanitize`), or why it is refused.
#[doc(hidden)]
pub fn sanitized_text(bytes: &[u8]) -> Result<String, String> {
    let text = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
    prescan(bytes)?;
    let doc = usvg::roxmltree::Document::parse_with_options(
        text,
        usvg::roxmltree::ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        },
    )
    .map_err(|e| e.to_string())?;
    crate::svg_sanitize::sanitize(&doc)
}

/// Run `f`, turning a panic into an error naming `what`: usvg and resvg are
/// large, and one of their panics must fail an image, not the app.
pub(super) fn guarded<T>(what: &str, f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|panic| {
        let message = panic
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| panic.downcast_ref::<String>().cloned())
            .unwrap_or_default();
        Err(format!("{what} panicked: {message}"))
    })
}

/// Whether a source names an SVG by its `.svg` extension (before any query
/// or fragment, any case) or a `data:image/svg+xml` media type.
pub fn source_says_svg(src: &str) -> bool {
    if let Some(data) = src.strip_prefix("data:") {
        let media = data.split([',', ';']).next().unwrap_or("");
        return media.trim().eq_ignore_ascii_case("image/svg+xml");
    }
    let path = src.split(['?', '#']).next().unwrap_or(src);
    path.len() >= 4 && path[path.len() - 4..].eq_ignore_ascii_case(".svg")
}
