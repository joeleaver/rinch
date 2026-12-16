//! The `<style>` sheets: the profile's selector forms, parsed, and matched
//! against the original tree so their declarations can be inlined.

use resvg::usvg::roxmltree::Node;

use super::refuse;

#[derive(Default)]
struct Compound {
    tag: Option<String>,
    classes: Vec<String>,
    ids: Vec<String>,
}

pub(super) struct Selector {
    /// `(first, combinator)` for a two-compound selector.
    first: Option<(Compound, char)>,
    last: Compound,
    pub(super) specificity: (u32, u32, u32),
}

pub(super) struct Rule {
    pub(super) selectors: Vec<Selector>,
    pub(super) declarations: Vec<(String, String, bool)>,
}

fn is_ident(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
}

fn compound(text: &str) -> Option<Compound> {
    let at = text.find(['.', '#']).unwrap_or(text.len());
    let (head, mut rest) = text.split_at(at);
    let mut c = Compound::default();
    if head == "*" {
    } else if is_ident(head) {
        c.tag = Some(head.to_string());
    } else if !(head.is_empty() && !rest.is_empty()) {
        return None;
    }
    while !rest.is_empty() {
        let (lead, body) = rest.split_at(1);
        let end = body.find(['.', '#']).unwrap_or(body.len());
        let name = &body[..end];
        if !is_ident(name) {
            return None;
        }
        if lead == "." {
            c.classes.push(name.to_string());
        } else {
            c.ids.push(name.to_string());
        }
        rest = &body[end..];
    }
    Some(c)
}

fn parse_selector(text: &str) -> Option<Selector> {
    let text = text.trim();
    // At most one combinator: split at the first one.
    let comb_at = text.find(|c: char| c.is_whitespace() || matches!(c, '>' | '+' | '~'));
    let (first, last) = match comb_at {
        None => (None, compound(text)?),
        Some(i) => {
            let (a, b) = text.split_at(i);
            let b = b.trim_start();
            let (comb, b) = match b.chars().next() {
                Some(c @ ('>' | '+' | '~')) => (c, b[1..].trim_start()),
                _ => (' ', b),
            };
            if b.contains(|c: char| c.is_whitespace() || matches!(c, '>' | '+' | '~')) {
                return None;
            }
            (Some((compound(a)?, comb)), compound(b)?)
        }
    };
    let spec = |c: &Compound| {
        (
            c.ids.len() as u32,
            c.classes.len() as u32,
            u32::from(c.tag.is_some()),
        )
    };
    let mut s = spec(&last);
    if let Some((f, _)) = &first {
        let f = spec(f);
        s = (s.0 + f.0, s.1 + f.1, s.2 + f.2);
    }
    Some(Selector {
        first,
        last,
        specificity: s,
    })
}

pub(super) fn parse_declarations(body: &str) -> Vec<(String, String, bool)> {
    body.split(';')
        .filter_map(|d| {
            let (p, v) = d.split_once(':')?;
            let v = v.trim();
            let (v, important) = match v.strip_suffix("!important") {
                Some(v) => (v.trim(), true),
                None => (v, false),
            };
            Some((p.trim().to_ascii_lowercase(), v.to_string(), important))
        })
        .collect()
}

/// A `<style>` sheet's rules, within the profile: no `@` rule; selectors of
/// type, `*`, `.class` and `#id` compounds with at most one combinator.
pub(super) fn parse_sheet(sheet: &str) -> Result<Vec<Rule>, String> {
    let mut css = String::with_capacity(sheet.len());
    let mut rest = sheet;
    while let Some(at) = rest.find("/*") {
        css.push_str(&rest[..at]);
        rest = match rest[at + 2..].find("*/") {
            Some(end) => &rest[at + 2 + end + 2..],
            None => "",
        };
    }
    css.push_str(rest);
    if css.contains('@') {
        return refuse("a CSS @ rule");
    }
    let mut rules = Vec::new();
    for rule in css.split('}') {
        if rule.trim().is_empty() {
            continue;
        }
        let Some((head, body)) = rule.split_once('{') else {
            return refuse("malformed CSS");
        };
        if body.contains('{') {
            return refuse("nested CSS");
        }
        let mut selectors = Vec::new();
        for s in head.split(',') {
            match parse_selector(s) {
                Some(sel) => selectors.push(sel),
                None => return refuse(format!("the CSS selector `{}`", s.trim())),
            }
        }
        rules.push(Rule {
            selectors,
            declarations: parse_declarations(body),
        });
    }
    Ok(rules)
}

fn compound_matches(c: &Compound, n: Node) -> bool {
    if !n.is_element() {
        return false;
    }
    if let Some(tag) = &c.tag
        && n.tag_name().name() != tag
    {
        return false;
    }
    let classes = n.attribute("class").unwrap_or("");
    c.classes
        .iter()
        .all(|k| classes.split_ascii_whitespace().any(|c| c == k))
        && c.ids
            .iter()
            .all(|id| n.attribute("id") == Some(id.as_str()))
}

pub(super) fn selector_matches(s: &Selector, n: Node, steps: &mut u64) -> bool {
    *steps += 1;
    if !compound_matches(&s.last, n) {
        return false;
    }
    let Some((first, comb)) = &s.first else {
        return true;
    };
    let mut hit = |m: Node| {
        *steps += 1;
        compound_matches(first, m)
    };
    match comb {
        '>' => n.parent_element().is_some_and(&mut hit),
        '+' => n.prev_sibling_element().is_some_and(&mut hit),
        '~' => {
            let mut p = n.prev_sibling_element();
            while let Some(m) = p {
                if hit(m) {
                    return true;
                }
                p = m.prev_sibling_element();
            }
            false
        }
        _ => n.ancestors().skip(1).filter(|a| a.is_element()).any(hit),
    }
}
