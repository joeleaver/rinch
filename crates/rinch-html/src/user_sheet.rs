//! A user style sheet: the app's own CSS for a document it did not write, as
//! a browser's user sheet (a mail client hiding quoted text behind a button,
//! greying a signature).
//!
//! Its selectors are matched against the document **as written**, parsed as
//! a browser parses it (html5ever, into [`depth`](crate::depth)'s arena),
//! before the allow-list strips the classes, ids and attributes (`type`,
//! `name`, `data-*`) they name. The matcher is the `selectors` crate, the one
//! Stylo and css-inline use. Each matched element is marked with
//! [`MARK`]`="i j"`, the indices of the rules it matched, sealed
//! ([`seal`](crate::seal)) until the allow-list opens it; the allow-list
//! drops any mark that is not sealed, which the document wrote itself. The
//! view adds each rule's declarations to the marked elements' `style`
//! ([`HtmlView`](crate::HtmlView)).
//!
//! Matching costs no pass over a parent's children per element: `A ~ B`
//! with `B` one compound (`#marker ~ *`, `.x ~ p.y`) is matched by one walk
//! along each parent's children, and the other combinators by the
//! `selectors` crate (`+` looks at one sibling, ` ` and `>` at ancestors).
//! Any other use of `~` falls to the crate, which walks back over earlier
//! siblings, and `:nth-child()` & co. count them: quadratic in a sibling
//! count the document controls.

use cssparser::{Delimiter, Token};
use html5ever::{Attribute, LocalName as Atom, QualName, local_name, ns};
use selectors::SelectorList;
use selectors::context::{
    MatchingContext, MatchingForInvalidation, MatchingMode, NeedsSelectorFlags, QuirksMode,
    SelectorCaches,
};
use selectors::matching::matches_selector_list;

use crate::depth::{Arena, Id, Kind, Node};
use crate::matcher::{El, Impl, parse};
use crate::seal::Seal;

/// The attribute a matched element is marked with: the indices of the rules
/// it matched, space-separated, so `[data-rinch-user~="2"]` selects rule 2's.
pub const MARK: &str = "data-rinch-user";

/// One rule of a user sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Rule {
    /// The selector list, as written (trimmed).
    pub selector: String,
    /// Its declarations, each made `!important`, joined by `; `.
    pub declarations: String,
}

/// The style rules of `css`, in order. At-rules (`@media`, `@import`…) are
/// left out, and so is a rule with no selector; a declaration that does not
/// parse is left out of its rule.
pub(crate) fn rules(css: &str) -> Vec<Rule> {
    let mut parser = cssparser::Parser::new(css);
    let mut out = Vec::new();
    loop {
        parser.skip_whitespace();
        if parser.is_exhausted() {
            break;
        }
        let start = parser.position();
        let state = parser.state();
        let at_rule = matches!(parser.next(), Ok(Token::AtKeyword(_)));
        parser.reset(&state);
        let prelude: Result<(), cssparser::ParseError<()>> =
            parser.parse_until_before(Delimiter::CurlyBracketBlock | Delimiter::Semicolon, |p| {
                while p.next().is_ok() {}
                Ok(())
            });
        let _ = prelude;
        let selector = parser.slice_from(start).trim().to_owned();
        match parser.next() {
            Ok(Token::CurlyBracketBlock) => {}
            // `@import …;` or a stray `;`.
            Ok(_) => continue,
            Err(_) => break,
        }
        let block: Result<String, cssparser::ParseError<()>> =
            parser.parse_nested_block(|p| Ok(declarations(p)));
        let declarations = block.unwrap_or_default();
        if !at_rule && !selector.is_empty() {
            out.push(Rule {
                selector,
                declarations,
            });
        }
    }
    out
}

/// A block's declarations, each `!important`, joined by `; `.
fn declarations(p: &mut cssparser::Parser<'_>) -> String {
    let mut out: Vec<String> = Vec::new();
    while !p.is_exhausted() {
        let start = p.position();
        let one: Result<(), cssparser::ParseError<()>> =
            p.parse_until_after(Delimiter::Semicolon, |p| {
                while p.next().is_ok() {}
                Ok(())
            });
        let _ = one;
        let text = p.slice_from(start).trim().trim_end_matches(';').trim();
        let Some((name, value)) = text.split_once(':') else {
            continue;
        };
        let name = name.trim();
        let value = without_important(value.trim()).trim();
        let ident = !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if ident && !value.is_empty() {
            out.push(format!("{name}: {value} !important"));
        }
    }
    out.join("; ")
}

/// `value` without a trailing `!important`, written as CSS allows it
/// (`! important`, any case, comments around it).
fn without_important(value: &str) -> &str {
    let mut parser = cssparser::Parser::new(value);
    // The start of each significant token (no whitespace, no comment).
    let mut tokens: Vec<(usize, bool, bool)> = Vec::new();
    loop {
        let at = parser.position().byte_index();
        let Ok(token) = parser.next_including_whitespace_and_comments() else {
            break;
        };
        let (bang, important) = match token {
            Token::WhiteSpace(_) | Token::Comment(_) => continue,
            Token::Delim('!') => (true, false),
            Token::Ident(i) => (false, i.eq_ignore_ascii_case("important")),
            _ => (false, false),
        };
        tokens.push((at, bang, important));
    }
    match tokens.as_slice() {
        [.., (at, true, false), (_, false, true)] => &value[..*at],
        _ => value,
    }
}

/// The parsed document `arena` with each element that `selectors` match
/// marked ([`MARK`]), and how many elements each matched: written back as
/// html5ever writes a parsed document (`<html><head>…<body>…`), about
/// `capacity` bytes, the marks sealed with `seal`. A [`MARK`] the
/// document wrote itself gives way to rinch's on a matched element; any
/// other is left for the allow-list, which drops every mark not sealed. A
/// selector that does not parse matches nothing. The document's `<html>`,
/// `<head>` and `<body>` are never marked.
pub(crate) fn mark(
    arena: &Arena,
    selectors: &[String],
    seal: &Seal,
    capacity: usize,
) -> (String, Vec<usize>) {
    let compiled: Vec<Vec<Part>> = selectors.iter().map(|s| compile(s)).collect();
    let matched = {
        let nodes = arena.nodes.borrow();
        matching(&nodes, &compiled)
    };
    let mut counts = vec![0; selectors.len()];
    let mark = QualName::new(None, ns!(), Atom::from(MARK));
    let mut nodes = arena.nodes.borrow_mut();
    for (id, node) in nodes.iter_mut().enumerate() {
        if matched[id].is_empty() {
            continue;
        }
        if let Kind::Element { name, attrs, .. } = &mut node.kind {
            for &i in &matched[id] {
                counts[i] += 1;
            }
            let rules: Vec<String> = matched[id].iter().map(usize::to_string).collect();
            attrs.retain(|a| a.name != mark);
            attrs.push(Attribute {
                name: mark.clone(),
                value: seal.close(&name.local, &rules.join(" ")).into(),
            });
        }
    }
    drop(nodes);
    (crate::depth::write(arena, capacity), counts)
}

/// One selector of a rule's list, ready to match.
enum Part {
    /// Matched by the `selectors` crate.
    Plain(SelectorList<Impl>),
    /// `left ~ right`, `right` one compound: matched along each parent's
    /// children in one walk.
    Later {
        left: SelectorList<Impl>,
        right: SelectorList<Impl>,
    },
}

/// A rule's selector list, split at its commas. Nothing if the list does
/// not parse (as a browser drops the whole rule).
fn compile(selector: &str) -> Vec<Part> {
    if parse(selector).is_err() {
        return Vec::new();
    }
    top_level_split(selector, |t| matches!(t, Token::Comma))
        .into_iter()
        .filter_map(|one| {
            let one = one.trim();
            if let Some((left, right)) = later_split(one)
                && let (Ok(left), Ok(right)) = (parse(left), parse(right))
            {
                return Some(Part::Later { left, right });
            }
            parse(one).ok().map(Part::Plain)
        })
        .collect()
}

/// `text` cut at each top-level token `at` says to cut at (nested blocks,
/// strings and attribute brackets are not top level).
fn top_level_split(text: &str, at: impl Fn(&Token<'_>) -> bool) -> Vec<&str> {
    let mut parser = cssparser::Parser::new(text);
    let mut out = Vec::new();
    let mut from = 0;
    loop {
        let before = parser.position().byte_index();
        let Ok(token) = parser.next_including_whitespace_and_comments() else {
            break;
        };
        if at(token) {
            out.push(&text[from..before]);
            from = parser.position().byte_index();
        }
    }
    out.push(&text[from..]);
    out
}

/// `(left, right)` when `selector` is `left ~ right` with `right` a single
/// compound (no combinator in it).
fn later_split(selector: &str) -> Option<(&str, &str)> {
    let pieces = top_level_split(selector, |t| matches!(t, Token::Delim('~')));
    if pieces.len() < 2 {
        return None;
    }
    let right = pieces.last()?.trim();
    let left_len = selector.len() - pieces.last()?.len() - 1;
    let left = selector[..left_len].trim();
    let combinator = top_level_split(right, |t| {
        matches!(t, Token::WhiteSpace(_) | Token::Delim('>' | '+' | '~'))
    });
    (combinator.len() == 1 && !left.is_empty() && !right.is_empty()).then_some((left, right))
}

/// For each node, the indices of the rules it matched, in order.
fn matching(nodes: &[Node], rules: &[Vec<Part>]) -> Vec<Vec<usize>> {
    // Each node's place among its parent's children, for the sibling
    // combinators.
    let mut index = vec![0; nodes.len()];
    for node in nodes {
        for (i, &c) in node.children.iter().enumerate() {
            index[c] = i;
        }
    }
    let mut out = vec![Vec::new(); nodes.len()];
    let mut caches = SelectorCaches::default();
    let mut context = MatchingContext::new(
        MatchingMode::Normal,
        None,
        &mut caches,
        QuirksMode::NoQuirks,
        NeedsSelectorFlags::No,
        MatchingForInvalidation::No,
    );
    let candidate = |id: Id| match &nodes[id].kind {
        Kind::Element { name, .. } => {
            !(name.ns == ns!(html)
                && matches!(
                    name.local,
                    local_name!("html") | local_name!("head") | local_name!("body")
                ))
        }
        _ => false,
    };
    // Every node is some parent's child once, so this visits each element
    // once, and each `~` part walks each child list once.
    for parent in nodes {
        // Per rule and part: whether an earlier sibling matched its `left`.
        let mut seen: Vec<Vec<bool>> = rules.iter().map(|r| vec![false; r.len()]).collect();
        for &id in &parent.children {
            if !matches!(nodes[id].kind, Kind::Element { .. }) {
                continue;
            }
            let element = El {
                nodes,
                index: &index,
                id,
            };
            let is_candidate = candidate(id);
            for (r, parts) in rules.iter().enumerate() {
                let mut hit = false;
                for (p, part) in parts.iter().enumerate() {
                    match part {
                        Part::Plain(list) => {
                            hit = hit
                                || (is_candidate
                                    && matches_selector_list(list, &element, &mut context));
                        }
                        Part::Later { left, right } => {
                            hit = hit
                                || (is_candidate
                                    && seen[r][p]
                                    && matches_selector_list(right, &element, &mut context));
                            if !seen[r][p] && matches_selector_list(left, &element, &mut context) {
                                seen[r][p] = true;
                            }
                        }
                    }
                }
                if hit {
                    out[id].push(r);
                }
            }
        }
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use std::cell::Cell;

    use super::{MARK, Seal, mark, rules};

    thread_local! {
        /// Calls of `prev_sibling_element`: the walk back over siblings.
        pub(crate) static SIBLING_STEPS: Cell<usize> = const { Cell::new(0) };
    }

    fn steps(doc: &str, selector: &str) -> (usize, usize) {
        SIBLING_STEPS.with(|s| s.set(0));
        let arena = crate::parse::read(doc, crate::parse::As::Document).arena;
        let (out, counts) = mark(&arena, &[selector.to_owned()], &Seal::of(doc), 0);
        assert!(out.contains(MARK));
        (counts[0], SIBLING_STEPS.with(Cell::get))
    }

    /// `#m ~ *` over n siblings walks no sibling list per element: an
    /// operation count, not a timing (the crate's own `~` walks back to the
    /// marker from each, n²/2 steps).
    #[test]
    fn a_later_sibling_selector_costs_no_walk_back_per_element() {
        let n = 2_000;
        let doc = format!("<p>keep</p><i id=m></i>{}", "<p>x</p>text".repeat(n));
        let (matched, walked) = steps(&doc, "#m ~ *");
        assert_eq!(matched, n);
        assert!(walked < n, "{walked} sibling steps for {n} siblings");
        let (matched, walked) = steps(&doc, "#m ~ p, i ~ p.none");
        assert_eq!(matched, n);
        assert!(walked < n, "{walked}");
        // `+` looks at one sibling each.
        let (matched, walked) = steps(&doc, "#m + p");
        assert_eq!(matched, 1);
        assert!(walked <= 2 * n + 2, "{walked}");
    }

    #[test]
    fn rules_are_read_as_a_style_sheet() {
        let r = rules(
            "/* c */ a.b , c { color : red ; margin:0!IMPORTANT; bad; :x; \
             padding: 1px ! important; border: 0 !important /* c */; }\n\
             @media x { d { e: f } } @import 'y'; ; g{}",
        );
        let got: Vec<(&str, &str)> = r
            .iter()
            .map(|r| (r.selector.as_str(), r.declarations.as_str()))
            .collect();
        assert_eq!(
            got,
            [
                (
                    "a.b , c",
                    "color: red !important; margin: 0 !important; \
                     padding: 1px !important; border: 0 !important"
                ),
                ("g", "")
            ]
        );
    }
}
