//! How long the selectors of a document's own sheets are, and how much work
//! the sheets are.
//!
//! css-inline matches a selector with the `selectors` crate, which goes one
//! call deeper for each combinator that matches, so how long one may be is
//! bounded apart from the nesting. It also tries every selector on every
//! element it may match, and copies the declarations onto each
//! ([`work`](crate::work) estimates how many steps that is). No sheet people
//! write comes near [`MAX_CHAIN`] or [`MAX_WORK`], and a document whose sheets
//! pass one is shown without them ([`depth::cap`](crate::depth::cap)).
//!
//! **What is counted is what css-inline matches.** The sheets are the same
//! `<style>` elements, in the order the parser made them, joined into one
//! text; the rules are split by the same `cssparser` rule parser, a prelude
//! being all of the text before a rule's `{`; the prelude is split at the
//! commas css-inline splits it at ([`selectors`], its own scan); and each
//! piece is read by the same tokenizer from a fresh start, as the `selectors`
//! crate reads it. At-rules css-inline skips are read too, which can only
//! count more. **When you bump css-inline, compare [`selectors`] and [`Rules`]
//! with its `parser.rs`.**

use std::collections::HashSet;

use cssparser::{ParseError, Parser, ParserState, StyleSheetParser, Token};
use html5ever::{expanded_name, local_name, ns};

use crate::depth::{Arena, Kind};
use crate::work::{self, Selector, Size};

/// The most combinators and brackets in one selector.
pub(crate) const MAX_CHAIN: usize = 64;

/// The most work the sheets may be, about one step of matching each.
const MAX_WORK: f64 = (1u32 << 28) as f64;

/// Whether `arena`'s `<style>` elements have a selector longer than
/// [`MAX_CHAIN`], or are more work than [`MAX_WORK`].
pub(crate) fn too_much(arena: &Arena) -> bool {
    let css = sheets(arena);
    if css.is_empty() {
        return false;
    }
    let mut rules = Rules::default();
    for _ in StyleSheetParser::new(&mut Parser::new(&css), &mut rules) {}
    let size = Size::of(arena);
    let mut read = Vec::new();
    for &(prelude, declarations) in &rules.found {
        for selector in selectors(prelude) {
            let selector = Selector::read(selector, &size);
            if selector.chain > MAX_CHAIN {
                return true;
            }
            read.push((selector, declarations as f64));
        }
    }
    let properties = rules.properties.len() as f64;
    // A layer's name is looked for among all the others.
    let once = (rules.layers as f64).powi(2) + work::counting(&size, &read);
    let too_much = |steps: f64| once + steps > MAX_WORK;
    // Nearly every sheet is fine even if each rule is for all elements.
    too_much(work::at_most(&size, &read, properties, rules.reading))
        && too_much(work::matching(arena, &read, properties, rules.reading))
}

/// The text of `arena`'s sheets, joined as css-inline joins them.
fn sheets(arena: &Arena) -> String {
    let nodes = arena.nodes.borrow();
    let mut css = String::new();
    for node in nodes.iter() {
        let Kind::Element { name, attrs, .. } = &node.kind else {
            continue;
        };
        if name.expanded() != expanded_name!(html "style")
            || attrs
                .iter()
                .any(|a| &*a.name.local == "data-css-inline" && &*a.value == "ignore")
        {
            continue;
        }
        if let Some(&first) = node.children.first()
            && let Kind::Text(text) = &nodes[first].kind
        {
            css.push_str(text);
            css.push('\n');
        }
    }
    css
}

/// Every rule in a sheet, those in at-rules' blocks included.
#[derive(Default)]
struct Rules<'i> {
    /// Each one's prelude, and how many declarations it has.
    found: Vec<(&'i str, usize)>,
    /// The names of all the properties declared.
    properties: HashSet<String>,
    /// The most steps finding a declaration's `!important` takes.
    reading: f64,
    /// How many cascade layers are named.
    layers: usize,
}

/// About how many steps css-inline takes to find `declaration`'s
/// `!important`: it looks for a `!`, then tokenizes all but plain values.
fn reading(declaration: &str) -> f64 {
    let bytes = declaration.len() as f64;
    if !declaration.contains('!') {
        bytes / 128.0
    } else if declaration.trim_end().ends_with("!important")
        && !declaration.contains(['"', '\'', '\\', '/', '[', '{'])
    {
        bytes / 8.0
    } else {
        bytes
    }
}

/// All that is left of `css`.
fn exhaust<'i>(css: &mut Parser<'i>) -> &'i str {
    let start = css.position();
    while css.next().is_ok() {}
    css.slice_from(start)
}

impl<'i> cssparser::QualifiedRuleParser<'i> for Rules<'i> {
    type Prelude = &'i str;
    type QualifiedRule = ();
    type Error = ();

    fn parse_prelude(&mut self, css: &mut Parser<'i>) -> Result<&'i str, ParseError<()>> {
        Ok(exhaust(css))
    }

    fn parse_block(
        &mut self,
        prelude: &'i str,
        _: &ParserState,
        css: &mut Parser<'i>,
    ) -> Result<(), ParseError<()>> {
        let mut declarations = 0;
        // Where the declaration being read starts.
        let mut first = None;
        loop {
            css.skip_whitespace();
            let at = css.position();
            let Ok(token) = css.next() else { break };
            match token {
                Token::Semicolon | Token::CurlyBracketBlock => {
                    if let Some(start) = first.take() {
                        self.reading = self.reading.max(reading(css.slice(start..at)));
                    }
                }
                Token::Ident(name) if first.is_none() => {
                    declarations += 1;
                    if !self.properties.contains(&**name) {
                        self.properties.insert(name.to_string());
                    }
                    first = Some(at);
                }
                _ => {
                    first.get_or_insert(at);
                }
            }
        }
        if let Some(start) = first {
            self.reading = self.reading.max(reading(css.slice_from(start)));
        }
        self.found.push((prelude, declarations));
        Ok(())
    }
}

impl<'i> cssparser::AtRuleParser<'i> for Rules<'i> {
    type Prelude = ();
    type AtRule = ();
    type Error = ();

    fn parse_prelude(
        &mut self,
        name: cssparser::CowRcStr<'i>,
        css: &mut Parser<'i>,
    ) -> Result<(), ParseError<()>> {
        let names = exhaust(css);
        if name.eq_ignore_ascii_case("layer") {
            self.layers += 1 + names.matches([',', '.']).count();
        }
        Ok(())
    }

    /// Recurses, as css-inline does; cssparser stops both at 128 blocks.
    fn parse_block(
        &mut self,
        (): (),
        _: &ParserState,
        css: &mut Parser<'i>,
    ) -> Result<(), ParseError<()>> {
        for _ in StyleSheetParser::new(css, self) {}
        Ok(())
    }
}

/// A rule's prelude split at its commas, exactly as css-inline 0.23 splits
/// it (`split_selector_list`): not in brackets, strings, comments or escapes.
fn selectors(prelude: &str) -> Vec<&str> {
    enum In {
        Code,
        String(u8),
        Comment,
    }
    let mut out = Vec::new();
    let mut from = 0;
    let (mut scan, mut depth, mut escaped, mut previous) = (In::Code, 0usize, false, 0u8);
    for (at, &byte) in prelude.as_bytes().iter().enumerate() {
        if escaped {
            escaped = false;
            previous = 0;
            continue;
        }
        match scan {
            In::Comment => {
                if previous == b'*' && byte == b'/' {
                    scan = In::Code;
                    previous = 0;
                    continue;
                }
            }
            In::String(quote) => {
                if byte == b'\\' {
                    escaped = true;
                } else if byte == quote {
                    scan = In::Code;
                }
            }
            In::Code => match byte {
                b'\\' => escaped = true,
                b'"' | b'\'' => scan = In::String(byte),
                b'*' if previous == b'/' => {
                    scan = In::Comment;
                    previous = 0;
                    continue;
                }
                b'(' | b'[' => depth += 1,
                b')' | b']' => depth = depth.saturating_sub(1),
                b',' if depth == 0 => {
                    out.push(&prelude[from..at]);
                    from = at + 1;
                    previous = 0;
                    continue;
                }
                _ => {}
            },
        }
        previous = byte;
    }
    out.push(&prelude[from..]);
    out
}

#[cfg(test)]
mod tests {
    use super::{MAX_CHAIN, too_much};
    use crate::parse::{As, read};

    fn unmatched(css: &str, body: &str) -> bool {
        let document = format!("<style>{css}</style>{body}");
        too_much(&read(&document, As::Document).arena)
    }

    #[test]
    fn ordinary_sheets_are_matched() {
        let license = format!("/* {} */", "word ".repeat(200));
        let list = "h1 a, h2 > a, ".repeat(100);
        let value = format!("p {{ font: {} }}", "a ".repeat(200));
        let chain = format!("{}a{{}}", "a > ".repeat(MAX_CHAIN));
        for css in [
            "a:is(b c, d e) f{}",
            &*format!("{license}a b{{}}"),
            &*format!("{list} b{{}}"),
            &*value,
            &*chain,
        ] {
            assert!(!unmatched(css, "<p>x"), "{css:.40}");
        }
        // Thousands of names, on thousands of elements.
        let names: String = (0..5_000)
            .map(|n| format!("table td.c{n}{{color:red;margin:0}}"))
            .collect();
        let rows = "<table><tr><td class=c1>x</table>".repeat(5_000);
        assert!(!unmatched(&names, &rows));
        // An old newsletter's, with its tags in capitals.
        let old: String = (0..60)
            .map(|n| format!("TD, P, A.x{n} {{ font: 12px arial; color: red; margin: 0 }}"))
            .collect();
        let rows = "<table><tr><td><p>x<td><a class=x1>y</a></table>".repeat(3_000);
        assert!(!unmatched(&old, &rows));
        // Thousands of rules with hundreds of properties, and siblings.
        let framework: String = (0..2_500)
            .map(|n| {
                format!(
                    ".c{n}, .d{n} > p {{ --a{}: 1; color: red; margin: 0 }}",
                    n % 400
                )
            })
            .collect();
        let striped = "tr:nth-child(2n + 1) td { color: red }";
        let spaced = "h1+p, h2+p, h3+p, p+p, ul+p, p+ul { margin: 0 }";
        for (css, body) in [
            (
                &*framework,
                "<tr><td class='c1 c2'><p class=c3>x".repeat(400),
            ),
            (striped, "<tr><td>a<td>b<td>c".repeat(2_000)),
            (spaced, "<p>x</p>\n".repeat(5_000)),
        ] {
            assert!(!unmatched(css, &format!("<table>{body}")), "{css:.40}");
        }
    }

    #[test]
    fn a_long_selector_is_found_wherever_it_is() {
        let long = "*+".repeat(100);
        for css in [
            format!("{long}*{{}}"),
            format!("a, {long}*, b{{}}"),
            format!("{long}*,;{{}}"),
            format!("a;b,{long}*,c;d{{}}"),
            format!("a:not({long}*){{}}"),
            format!("@layer x {{ @media y {{ {long}* {{}} }} }}"),
            format!("\"\n\" , {long}* , \"{{}}"),
            format!("{}*{}{{}}", ":not(".repeat(200), ")".repeat(200)),
        ] {
            assert!(unmatched(&css, ""), "{css:.60}");
        }
    }

    #[test]
    fn sheets_that_are_too_much_work_are_not_matched() {
        let body = format!("<b></b>{}", "<i></i>".repeat(5_000));
        for css in [
            "*{}".repeat(60_000),
            "b ~ i{}".repeat(20),
            // The same names, written in other ways.
            "B{}".repeat(60_000),
            "\\42 {}".repeat(60_000),
            (0..20_000).map(|n| format!("@layer a{n};")).collect(),
            "i{color:1 ! important}".repeat(3_000),
            format!(
                "*{{{}}}",
                (0..1_000).map(|n| format!("--a{n}:1;")).collect::<String>()
            ),
        ] {
            assert!(unmatched(&css, &body), "{css:.40}");
        }
        // Long lists of classes.
        let many: String = (0..220).map(|n| format!("a{n} ")).collect();
        let body = format!("<i class='{many}'></i>").repeat(3_000) + "<i class=zz></i>";
        assert!(unmatched(&"i.zz{}".repeat(3_000), &body));
        // One element, and one beside the root.
        let body = format!("<p class='{}'>", "a ".repeat(20_000));
        assert!(unmatched(&".a{}".repeat(20_000), &body));
        let body = "</html>".to_owned() + &"<!---->".repeat(20_000);
        assert!(unmatched(&":root{}".repeat(20_000), &body));
    }
}
