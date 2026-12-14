//! The tests' CSS reader: the style rules of a sheet, and whether a
//! selector can match only inside rinch's own markup.

/// One style rule: its selectors and the property names it declares.
#[derive(Debug, PartialEq)]
pub(super) struct Rule {
    pub(super) selectors: Vec<String>,
    pub(super) properties: Vec<String>,
}

/// Every style rule in `css`, with its selector list split into selectors (at
/// top-level commas: `:where(a, b)` is one selector) and the property names of
/// its declarations. The contents of `@keyframes` (`from`, `50%`) and of
/// descriptor blocks (`@font-face`) are not style rules and are skipped; the
/// contents of a group rule (`@media`, `@supports`, `@layer`, `@container`,
/// `@scope`, `@starting-style`, `@document`) are style rules and are read.
/// A rule inside `@scope (.rinch-a)` is read as written, without its scope,
/// so it is taken for page-level unless its own selector is scoped: the
/// reader errs towards flagging.
pub(super) fn rules(css: &str) -> Vec<Rule> {
    let mut text = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(start) = rest.find("/*") {
        text.push_str(&rest[..start]);
        let end = rest[start..].find("*/").expect("closed comment") + start + 2;
        rest = &rest[end..];
    }
    text.push_str(rest);

    // Per open block: whether its children are style rules, and the index in
    // `out` of the style rule it is the body of.
    let mut blocks: Vec<(bool, Option<usize>)> = Vec::new();
    let mut out: Vec<Rule> = Vec::new();
    let mut prelude = String::new();
    let declare = |out: &mut Vec<Rule>, rule: Option<usize>, decl: &str| {
        if let (Some(i), Some((name, _))) = (rule, decl.split_once(':')) {
            out[i].properties.push(name.trim().to_string());
        }
    };
    for ch in text.chars() {
        match ch {
            '{' => {
                let head = prelude.trim().to_string();
                prelude.clear();
                let in_rules = blocks.last().is_none_or(|b| b.0);
                if let Some(at) = head.strip_prefix('@') {
                    let name = at.split(|c: char| !c.is_alphanumeric() && c != '-').next();
                    let group = matches!(
                        name,
                        Some(
                            "media"
                                | "supports"
                                | "layer"
                                | "container"
                                | "scope"
                                | "starting-style"
                                | "document"
                        )
                    );
                    blocks.push((in_rules && group, None));
                } else if in_rules {
                    out.push(Rule {
                        selectors: split_selectors(&head),
                        properties: Vec::new(),
                    });
                    // A style rule's body is declarations, not rules.
                    blocks.push((false, Some(out.len() - 1)));
                } else {
                    blocks.push((false, None));
                }
            }
            '}' => {
                // The last declaration of a block may have no `;`.
                let rule = blocks.pop().and_then(|b| b.1);
                declare(&mut out, rule, &prelude);
                prelude.clear();
            }
            ';' => {
                let rule = blocks.last().and_then(|b| b.1);
                declare(&mut out, rule, &prelude);
                prelude.clear();
            }
            _ => prelude.push(ch),
        }
    }
    out
}

/// A selector list split at its top-level commas.
pub(super) fn split_selectors(list: &str) -> Vec<String> {
    let mut out = Vec::new();
    let (mut depth, mut start) = (0usize, 0);
    for (i, ch) in list.char_indices() {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                out.push(list[start..i].trim().to_string());
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(list[start..].trim().to_string());
    out
}

/// Every selector in `css`, rule by rule.
pub(super) fn selectors(css: &str) -> Vec<String> {
    rules(css).into_iter().flat_map(|r| r.selectors).collect()
}

/// A selector that can match only inside rinch's own markup: its subject (the
/// element it matches) is a rinch element, or inside one.
///
/// The selector is read as compounds joined by combinators. A compound that
/// [requires rinch markup](compound_requires_rinch) scopes the subject when
/// the subject is that element or inside it: each combinator after it, read
/// towards the subject, moves from "the element itself" to "inside it" (a
/// descendant or child combinator) or "beside it" (`+`, `~`); a descendant of
/// an element beside it is outside it, and anything beside or below an
/// element inside it is inside it too. So `.rinch-a h1`, `.rinch-a p + span`
/// and `.rinch-a:focus + .rinch-b` are scoped, `.rinch-b + p` and
/// `.rinch-b + div p` are not.
///
/// The document root is **not** scoped: `:root` is the page's `<html>`, and a
/// property declared there is the page's (see [`page_level_declarations`]).
pub(super) fn is_scoped(selector: &str) -> bool {
    #[derive(Clone, Copy, PartialEq)]
    enum Rel {
        Itself,
        Inside,
        Beside,
        Outside,
    }
    let (compounds, combinators) = split_compounds(selector);
    compounds.iter().enumerate().any(|(i, compound)| {
        compound_requires_rinch(compound)
            && matches!(
                combinators[i..].iter().fold(Rel::Itself, |rel, &c| {
                    let down = c == ' ' || c == '>';
                    match (rel, down) {
                        (Rel::Itself, true) | (Rel::Inside, _) => Rel::Inside,
                        (Rel::Itself | Rel::Beside, false) => Rel::Beside,
                        (Rel::Beside, true) | (Rel::Outside, _) => Rel::Outside,
                    }
                }),
                Rel::Itself | Rel::Inside
            )
    })
}

/// A selector split into its compounds and the combinators between them
/// (`' '` for a descendant): `combinators[i]` joins `compounds[i]` to
/// `compounds[i + 1]`. Brackets, parentheses and quoted strings are read
/// whole, so `[class*=" rinch-"]` and `:is(a b)` stay in one compound.
fn split_compounds(selector: &str) -> (Vec<String>, Vec<char>) {
    let mut compounds = vec![String::new()];
    let mut combinators = Vec::new();
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    // A combinator seen since the last compound character, not yet applied.
    let mut pending: Option<char> = None;
    for ch in selector.trim().chars() {
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            }
        } else if depth == 0 && (ch.is_whitespace() || matches!(ch, '>' | '+' | '~')) {
            // An explicit combinator wins over the whitespace around it.
            if !ch.is_whitespace() || pending.is_none() {
                pending = Some(if ch.is_whitespace() { ' ' } else { ch });
            }
            continue;
        } else {
            match ch {
                '"' | '\'' => quote = Some(ch),
                '(' | '[' => depth += 1,
                ')' | ']' => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
        if let Some(c) = pending.take() {
            combinators.push(c);
            compounds.push(String::new());
        }
        compounds.last_mut().expect("one compound").push(ch);
    }
    (compounds, combinators)
}

/// Whether every element `compound` matches is rinch markup: one of its
/// simple selectors is a rinch class (`.rinch-…`), the attribute form that
/// matches any (`[class^="rinch-"]`, `[class*=" rinch-"]`), a `data-rinch…`
/// attribute, the full-page root (`#rinch-root`, `[id="rinch-root"]`), or an
/// `:is()` / `:where()` whose every argument [`is_scoped`]. `:not()`, `:has()`
/// and the rest scope nothing: `body:not(.rinch-a)` matches the page's body,
/// and `:is(body, .rinch-a)` does too.
fn compound_requires_rinch(compound: &str) -> bool {
    simple_selectors(compound).iter().any(|simple| {
        let simple = simple.as_str();
        if let Some(inner) = simple
            .strip_prefix(":is(")
            .or_else(|| simple.strip_prefix(":where("))
            .and_then(|s| s.strip_suffix(')'))
        {
            return split_selectors(inner).iter().all(|s| is_scoped(s));
        }
        simple.starts_with(".rinch-")
            || simple == "#rinch-root"
            || simple.starts_with("[data-rinch")
            || matches!(
                simple,
                "[class^=\"rinch-\"]" | "[class*=\" rinch-\"]" | "[id=\"rinch-root\"]"
            )
    })
}

/// A compound split into its simple selectors (`a.b:c(d)::e` → `a`, `.b`,
/// `:c(d)`, `::e`), brackets, parentheses and quotes read whole.
fn simple_selectors(compound: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    let mut prev = '\0';
    for ch in compound.chars() {
        let starts = quote.is_none()
            && depth == 0
            && matches!(ch, '.' | '#' | '[' | ':')
            // The second colon of `::` continues the pseudo-element.
            && !(ch == ':' && prev == ':');
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            }
        } else {
            match ch {
                '"' | '\'' => quote = Some(ch),
                '(' | '[' => depth += 1,
                ')' | ']' => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
        if starts || out.is_empty() {
            out.push(String::new());
        }
        out.last_mut().expect("one simple selector").push(ch);
        prev = ch;
    }
    out
}

/// Every declaration in `css` that applies to an element of the page, as
/// `(selector list, property)`: the properties of each rule with a selector
/// [`is_scoped`] does not accept. A custom property (`--*`) is not one: it
/// changes no computed style until a rule uses it through `var()`.
pub(super) fn page_level_declarations(css: &str) -> Vec<(String, String)> {
    rules(css)
        .into_iter()
        .filter(|r| !r.selectors.iter().all(|s| is_scoped(s)))
        .flat_map(|r| {
            let list = r.selectors.join(", ");
            r.properties
                .into_iter()
                .filter(|p| !p.starts_with("--"))
                .map(move |p| (list.clone(), p))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The test's own reader: a selector outside a rinch class is found, keyframe
    /// stops are not taken for selectors, and a `:root` rule's own properties are
    /// page-level while its custom properties are not.
    #[test]
    fn rule_reader_finds_page_level_declarations_and_skips_keyframes() {
        let css = "/* c { } */ :root { --a: 1; color-scheme: dark } \
               @media (x) { body, .rinch-a h1 { m: 0 } } \
               @keyframes k { from { o: 0 } 50% { o: 1 } } .rinch-b + p { c: red } \
               :where([class^=\"rinch-\"], [class*=\" rinch-\"]) { s: 1; }";
        assert_eq!(
            selectors(css),
            [
                ":root",
                "body",
                ".rinch-a h1",
                ".rinch-b + p",
                ":where([class^=\"rinch-\"], [class*=\" rinch-\"])"
            ]
        );
        let unscoped: Vec<_> = selectors(css)
            .into_iter()
            .filter(|s| !is_scoped(s))
            .collect();
        assert_eq!(unscoped, [":root", "body", ".rinch-b + p"]);
        let list = |s: &str, p: &str| (s.to_string(), p.to_string());
        assert_eq!(
            page_level_declarations(css),
            [
                list(":root", "color-scheme"),
                list("body, .rinch-a h1", "m"),
                list(".rinch-b + p", "c"),
            ]
        );
    }

    /// #3195: a rinch marker only scopes a selector when the subject is that
    /// element or inside it. Under `:not()` it scopes nothing, in an `:is()` /
    /// `:where()` list only if every argument is scoped, and through a
    /// sibling combinator only when the sibling is itself inside rinch markup.
    #[test]
    fn is_scoped_reads_the_subject() {
        let rinch = "[class^=\"rinch-\"], [class*=\" rinch-\"]";
        for scoped in [
            ".rinch-a".to_string(),
            ".rinch-a h1".into(),
            ".rinch-a > p".into(),
            ".rinch-a p + span".into(),
            ".rinch-a:focus + .rinch-b".into(),
            "div.rinch-a::before".into(),
            "[data-rinch-x] p".into(),
            "[id=\"rinch-root\"]".into(),
            ":is(.rinch-a, .rinch-b) p".into(),
            format!(":where({rinch}):focus-visible"),
            format!(":where({rinch})::after"),
            format!(":where({rinch}) :focus:not(:focus-visible)"),
            ":where(.rinch-a *)".into(),
        ] {
            assert!(is_scoped(&scoped), "{scoped} should be scoped");
        }
        for page in [
            ":root",
            "body",
            "*",
            "body:not(.rinch-a)",
            ":not(.rinch-a)",
            ":is(body, .rinch-a)",
            ":where(body, .rinch-a) p",
            ".rinch-b + p",
            ".rinch-b ~ p",
            ".rinch-b + div p",
            "p:has(.rinch-a)",
            "[title=\".rinch-a\"]",
            "[title=\" .rinch-a p\"]",
        ] {
            assert!(!is_scoped(page), "{page} matches the page");
        }
    }

    /// #3195: the rules inside `@container`, `@scope` and `@starting-style`
    /// are read, so a page-level declaration there is seen; a keyframe stop
    /// and a descriptor block are still not rules.
    #[test]
    fn rule_reader_reads_into_every_group_rule() {
        let css = "@container (min-width: 1px) { body { a: 1 } } \
                   @scope (.rinch-a) { p { b: 1 } } \
                   @starting-style { h1 { c: 1 } .rinch-x { d: 1 } } \
                   @layer x { @starting-style { a { e: 1 } } } \
                   @font-face { font-family: f } @keyframes k { to { o: 1 } }";
        let list = |s: &str, p: &str| (s.to_string(), p.to_string());
        assert_eq!(
            page_level_declarations(css),
            [
                list("body", "a"),
                list("p", "b"),
                list("h1", "c"),
                list("a", "e"),
            ]
        );
    }
}
