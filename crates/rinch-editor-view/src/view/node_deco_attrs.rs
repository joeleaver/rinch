//! The attributes node decorations put on one host element beside its classes
//! (`style`, `title`, `data-*`, …; #3099).
//!
//! Each attribute laid on the element remembers what was **under** it: the
//! element's own value, which comes back when the decoration goes. The view
//! writes some of those attributes itself (an indent's `margin-left`, a cell's
//! `grid-column`, a node's own `data-*`), so before any such write it takes
//! the decorations' off ([`HostAttrs::lift`]) and writes the bare element; the
//! decoration pass that follows every document diff lays them on again. So a
//! write of the view never lands on a decoration's value, and what is
//! remembered as the element's own is never out of date.

use rinch_core::dom::{NodeHandle, serialize_declarations, split_declarations_keeping_duplicates};

/// What node decorations have put on one host element, `class` aside.
#[derive(Debug, Default)]
pub(super) struct HostAttrs {
    /// Every attribute of every decoration of the node, in draw order, as
    /// asked for last time.
    asked: Vec<(String, String)>,
    /// What is on the element for them, one entry per name.
    laid: Vec<Laid>,
    /// Taken off for a write of the view's own and not laid on again yet.
    lifted: bool,
}

/// One attribute laid on an element.
#[derive(Debug)]
struct Laid {
    name: String,
    /// The decorations' value: for `style`, their declarations alone.
    ours: String,
    /// The attribute as it was written: `ours`, for `style` after the
    /// element's own declarations.
    written: String,
    /// The element's own value, `None` where it had no such attribute.
    under: Option<String>,
}

impl HostAttrs {
    /// Make `el` carry `asked` (every decoration's attributes, in draw order)
    /// over its own. Writes nothing when that is what was asked for last time.
    /// Returns whether the element was written since the last call.
    pub(super) fn set<'a>(
        &mut self,
        el: &NodeHandle,
        asked: impl Iterator<Item = (&'a str, &'a str)> + Clone,
    ) -> bool {
        let mut held = self.asked.iter();
        let same = asked
            .clone()
            .all(|(n, v)| held.next().is_some_and(|h| h.0 == n && h.1 == v))
            && held.next().is_none();
        if same && !self.lifted {
            return false;
        }
        self.asked = asked.map(|(n, v)| (n.to_string(), v.to_string())).collect();
        let lifted = std::mem::take(&mut self.lifted);
        self.lay(el) || lifted
    }

    /// Whether nothing is asked for and nothing is owed.
    pub(super) fn is_empty(&self) -> bool {
        self.asked.is_empty() && !self.lifted
    }

    /// Take everything off `el`, which has its own values again, until the next
    /// [`Self::set`].
    pub(super) fn lift(&mut self, el: &NodeHandle) {
        for laid in std::mem::take(&mut self.laid) {
            let now = el.get_attribute(&laid.name);
            let own = laid.beneath(now.as_deref());
            put(el, &laid.name, now, own);
            self.lifted = true;
        }
    }

    /// The host element was replaced by `el`: put the same attributes on it.
    pub(super) fn move_to(&mut self, el: &NodeHandle) {
        self.laid.clear();
        self.lifted = false;
        self.lay(el);
    }

    /// Bring `el` from what is laid on it to what is asked for.
    fn lay(&mut self, el: &NodeHandle) -> bool {
        let mut old = std::mem::take(&mut self.laid);
        let mut wrote = false;
        for (name, ours) in merged(&self.asked) {
            let now = el.get_attribute(&name);
            let under = match old.iter().position(|l| l.name == name) {
                Some(at) => old.swap_remove(at).beneath(now.as_deref()),
                None => now.clone(),
            };
            let written = match &under {
                Some(own) if name == "style" => after_own(own, &ours),
                _ => ours.clone(),
            };
            wrote |= put(el, &name, now, Some(written.clone()));
            self.laid.push(Laid {
                name,
                ours,
                written,
                under,
            });
        }
        for gone in old {
            let now = el.get_attribute(&gone.name);
            let own = gone.beneath(now.as_deref());
            wrote |= put(el, &gone.name, now, own);
        }
        wrote
    }
}

impl Laid {
    /// The value the element would have without this one, given the value it
    /// has `now`. Where something else has written the attribute since, its
    /// value stays, and of a `style` only the decorations' declarations go.
    fn beneath(&self, now: Option<&str>) -> Option<String> {
        if now == Some(self.written.as_str()) {
            return self.under.clone();
        }
        let now = now?;
        if self.name != "style" {
            return Some(now.to_string());
        }
        let mut left = split_declarations_keeping_duplicates(now);
        let ours = split_declarations_keeping_duplicates(&self.ours);
        for decl in &ours {
            if let Some(at) = left.iter().rposition(|d| d == decl) {
                left.remove(at);
            }
        }
        // A writer that keeps one declaration per property (the browser's
        // CSSOM) dropped the element's own under ours.
        let own = split_declarations_keeping_duplicates(self.under.as_deref().unwrap_or(""));
        let lost: Vec<_> = own
            .into_iter()
            .filter(|(name, _)| {
                ours.iter().any(|(n, _)| n == name) && !left.iter().any(|(n, _)| n == name)
            })
            .collect();
        left.splice(0..0, lost);
        (!left.is_empty()).then(|| serialize_declarations(&left))
    }
}

/// Write `value` as `el`'s attribute `name`, or remove it, unless that is what
/// it is `now`. Returns whether it wrote.
fn put(el: &NodeHandle, name: &str, now: Option<String>, value: Option<String>) -> bool {
    if now == value {
        return false;
    }
    match value {
        Some(value) => el.set_attribute(name, &value),
        None => el.remove_attribute(name),
    }
    true
}

/// The value of each name in `asked`, in the order first named: the last one
/// given, and for `style` every declaration in order, so that CSS's own rule
/// picks the later one per property. A `style` with no declaration is none.
fn merged(asked: &[(String, String)]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for (name, value) in asked {
        let value = if name == "style" {
            declarations(value)
        } else {
            value.clone()
        };
        match out.iter_mut().find(|(n, _)| n == name) {
            Some((_, held)) if name == "style" => *held = after_own(held, &value),
            Some((_, held)) => *held = value,
            None => out.push((name.clone(), value)),
        }
    }
    out.retain(|(name, value)| name != "style" || !value.is_empty());
    out
}

/// `later`'s declarations after `own`'s.
fn after_own(own: &str, later: &str) -> String {
    let own = own.trim_end_matches(|c: char| c == ';' || c.is_ascii_whitespace());
    match (own.is_empty(), later.is_empty()) {
        (true, _) => later.to_string(),
        (_, true) => own.to_string(),
        _ => format!("{own}; {later}"),
    }
}

/// The declarations of one decoration's `style`, in the form
/// [`serialize_declarations`] writes. One that is not [`closed`] is left out:
/// it would swallow the declarations written after it, which may be another
/// plugin's.
fn declarations(style: &str) -> String {
    let mut decls = split_declarations_keeping_duplicates(style);
    decls.retain(|(name, value)| closed(name) && closed(value));
    serialize_declarations(&decls)
}

/// Whether `css` ends all it starts: every bracket by its own kind, every
/// string on its line, every comment and escape.
fn closed(css: &str) -> bool {
    let css = css.as_bytes();
    let mut open = Vec::new();
    let mut at = 0;
    while let Some(&c) = css.get(at) {
        at += 1;
        let end = match c {
            b'\\' => (at < css.len()).then_some(at + 1),
            b'"' | b'\'' => end_of(css, at, c),
            b'/' if css.get(at) == Some(&b'*') => {
                let text = &css[at + 1..];
                let end = text.windows(2).position(|w| w == b"*/");
                end.map(|end| at + 1 + end + 2)
            }
            b'(' if starts_bare_url(css, at) => end_of(css, at, b')'),
            b'(' | b'[' | b'{' => {
                open.push(match c {
                    b'(' => b')',
                    b'[' => b']',
                    _ => b'}',
                });
                Some(at)
            }
            b')' | b']' | b'}' => (open.pop() == Some(c)).then_some(at),
            _ => Some(at),
        };
        match end {
            Some(end) => at = end,
            None => return false,
        }
    }
    open.is_empty()
}

/// Past the `close` that ends what starts at `at`: a quoted string, which a
/// line break ends as an error (`None`), or a `url(…)` without quotes.
fn end_of(css: &[u8], mut at: usize, close: u8) -> Option<usize> {
    loop {
        match *css.get(at)? {
            b'\\' => at += 2,
            b'\n' | b'\r' | b'\x0c' if close != b')' => return None,
            c if c == close => return Some(at + 1),
            _ => at += 1,
        }
    }
}

/// Whether the bracket before `at` opens a `url(…)` without quotes, in which
/// brackets and quotes mean nothing.
fn starts_bare_url(css: &[u8], at: usize) -> bool {
    let before = &css[..at - 1];
    let word = before
        .iter()
        .rev()
        .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'\\' | 0x80..))
        .count();
    let first = css[at..].iter().find(|c| !c.is_ascii_whitespace());
    before[before.len() - word..].eq_ignore_ascii_case(b"url")
        && !matches!(first, Some(b'"' | b'\''))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn merge(asked: &[(&str, &str)]) -> Vec<(String, String)> {
        let asked: Vec<_> = asked
            .iter()
            .map(|(n, v)| (n.to_string(), v.to_string()))
            .collect();
        merged(&asked)
    }

    #[test]
    fn several_decorations_merge_by_name_and_styles_join() {
        for (asked, want) in [
            (&[("title", "a"), ("title", "b")][..], &[("title", "b")][..]),
            (&[("title", "a"), ("title", "")], &[("title", "")]),
            (
                &[
                    ("style", " color: red; "),
                    ("role", "note"),
                    ("style", "/* x */ COLOR:blue;margin:0"),
                ],
                &[
                    ("style", "color: red; color: blue; margin: 0"),
                    ("role", "note"),
                ],
            ),
            // No declaration at all is no attribute.
            (&[("style", " ; nonsense; ")], &[]),
            // One left open takes nothing after it along.
            (
                &[
                    ("style", "margin: 0; background: url(\"x"),
                    ("style", "width: calc(1px"),
                    ("style", "color: red"),
                ],
                &[("style", "margin: 0; color: red")],
            ),
            // Nor one whose brackets do not pair up, or whose string breaks.
            (
                &[
                    ("style", "margin: ([)]; top: 0"),
                    ("style", "content: \"a\nb\""),
                    ("style", "left: 0\\"),
                    ("style", "color: red"),
                ],
                &[("style", "top: 0; color: red")],
            ),
            // What only looks like that stays.
            (
                &[
                    ("style", "background: url(a[b'c)"),
                    ("style", "content: \")\\\"\"; width: calc((1px + 2px) * 2)"),
                    ("style", "--x: { a: [1] } /* ( */ 2px"),
                ],
                &[(
                    "style",
                    "background: url(a[b'c); content: \")\\\"\"; \
                     width: calc((1px + 2px) * 2); --x: { a: [1] } /* ( */ 2px",
                )],
            ),
            (
                &[("style", "content: \"a;b\"; color: red")],
                &[("style", "content: \"a;b\"; color: red")],
            ),
        ] {
            let want: Vec<_> = want
                .iter()
                .map(|(n, v)| (n.to_string(), v.to_string()))
                .collect();
            assert_eq!(merge(asked), want, "{asked:?}");
        }
    }
}
