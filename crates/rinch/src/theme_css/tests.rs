//! #3191: `BaseStyles::Off` declares nothing on an element of the page an
//! island is mounted into.

use super::generate_theme_css_string;
use rinch_core::element::ThemeProviderProps;
use rinch_core::{BaseStyles, ComponentStyles};

/// One style rule: its selectors and the property names it declares.
#[derive(Debug, PartialEq)]
struct Rule {
    selectors: Vec<String>,
    properties: Vec<String>,
}

/// Every style rule in `css`, with its selector list split into selectors (at
/// top-level commas: `:where(a, b)` is one selector) and the property names of
/// its declarations. The contents of `@keyframes` (`from`, `50%`) and of
/// descriptor blocks (`@font-face`) are not style rules and are skipped; a
/// conditional group's (`@media`, `@supports`, `@layer`) are style rules and
/// are read.
fn rules(css: &str) -> Vec<Rule> {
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
                    let group = matches!(name, Some("media" | "supports" | "layer"));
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
fn split_selectors(list: &str) -> Vec<String> {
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
fn selectors(css: &str) -> Vec<String> {
    rules(css).into_iter().flat_map(|r| r.selectors).collect()
}

/// A selector that can match only inside rinch's own markup. What follows the
/// last sibling combinator (`+`, `~`) must name a rinch class or attribute
/// itself or on an ancestor: `.rinch-a + p` matches a page's `p` next to
/// rinch markup, while `.rinch-a h1` and `.rinch-a:focus + .rinch-b` match
/// only rinch's own. A rinch class is `.rinch-…`, or the attribute form
/// `[class^="rinch-"]` / `[class*=" rinch-"]` that matches any of them.
///
/// The document root is **not** scoped: `:root` is the page's `<html>`, and a
/// property declared there is the page's (see [`page_level_declarations`]).
fn is_scoped(selector: &str) -> bool {
    let after_siblings = selector.rsplit(['+', '~']).next().unwrap_or(selector);
    after_siblings.contains(".rinch-")
        || after_siblings.contains("[data-rinch")
        || after_siblings.contains("[class^=\"rinch-\"]")
        || after_siblings.contains("[class*=\" rinch-\"]")
}

/// Every declaration in `css` that applies to an element of the page, as
/// `(selector list, property)`: the properties of each rule with a selector
/// [`is_scoped`] does not accept. A custom property (`--*`) is not one: it
/// changes no computed style until a rule uses it through `var()`.
fn page_level_declarations(css: &str) -> Vec<(String, String)> {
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

fn sheet(base: BaseStyles, components: ComponentStyles, dark: bool) -> String {
    generate_theme_css_string(&ThemeProviderProps {
        base_styles: base,
        component_styles: components,
        dark_mode: dark,
        ..Default::default()
    })
}

/// With the base styles off, the sheet an island injects (component sheet off
/// or layered) declares nothing on an element of the page: its one page-level
/// rule is the `:root` block of custom properties, and every other rule is
/// rinch-scoped. So no `html`, `body`, heading, link, `*` or focus rule, and
/// no `color-scheme` on `:root`, which would turn a dark page's form controls,
/// scrollbars and canvas light.
#[test]
fn base_styles_off_declares_nothing_on_the_page() {
    for components in [ComponentStyles::Off, ComponentStyles::Layered] {
        for dark in [false, true] {
            let css = sheet(BaseStyles::Off, components, dark);
            let page = page_level_declarations(&css);
            assert!(
                page.is_empty(),
                "{components:?} dark={dark}: declarations on the host page: {page:?}"
            );
            let unscoped: Vec<String> = selectors(&css)
                .into_iter()
                .filter(|s| s != ":root" && !is_scoped(s))
                .collect();
            assert!(
                unscoped.is_empty(),
                "{components:?} dark={dark}: selectors that match the host page: {unscoped:?}"
            );
            assert!(css.contains("--rinch-color-text:"), "the variables stay");
            assert!(
                !css.contains("prefers-reduced-motion"),
                "the reduced-motion rule matches every element of the page"
            );
        }
    }
}

/// The theme's colour scheme still reaches rinch's own markup under `Off`:
/// its native parts (scrollbars, a text field's caret and selection, a date
/// picker) follow the island's scheme rather than the page's, as the
/// `--rinch-*` colours the components paint with do.
#[test]
fn base_styles_off_scopes_the_color_scheme_to_rinch_markup() {
    for (dark, scheme) in [(false, "light"), (true, "dark")] {
        let css = sheet(BaseStyles::Off, ComponentStyles::Off, dark);
        let scoped: Vec<Rule> = rules(&css)
            .into_iter()
            .filter(|r| r.properties.iter().any(|p| p == "color-scheme"))
            .collect();
        assert_eq!(scoped.len(), 1, "dark={dark}: {scoped:?}");
        assert!(
            scoped[0].selectors.iter().all(|s| is_scoped(s)),
            "{scoped:?}"
        );
        assert!(css.contains(&format!("color-scheme: {scheme};")), "{css}");
    }
}

/// Only the theme's base styles go: the component sheet is still there when
/// `component_styles` asks for it.
#[test]
fn base_styles_off_keeps_the_component_sheet() {
    let css = sheet(BaseStyles::Off, ComponentStyles::Unlayered, false);
    assert!(css.contains(".rinch-button"));
    assert!(selectors(&css).iter().all(|s| s != "body" && s != "h1"));
}

/// The default is unchanged: the base styles, reduced-motion rule included,
/// are written as before, and the scheme is declared on `:root`.
#[test]
fn base_styles_global_is_the_default_and_unchanged() {
    assert_eq!(BaseStyles::default(), BaseStyles::Global);
    let css = sheet(BaseStyles::Global, ComponentStyles::Off, false);
    let all = selectors(&css);
    for s in ["html", "body", "h1", "h6", "a", "*"] {
        assert!(all.iter().any(|x| x == s), "{s} missing from {all:?}");
    }
    assert!(css.contains("prefers-reduced-motion"));
    assert!(
        page_level_declarations(&css).contains(&(":root".into(), "color-scheme".into())),
        "the reader sees a page-level declaration"
    );
    assert_eq!(
        css,
        generate_theme_css_string(&ThemeProviderProps {
            component_styles: ComponentStyles::Off,
            ..Default::default()
        })
    );
}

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
