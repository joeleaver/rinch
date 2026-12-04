//! #3191: `BaseStyles::Off` leaves no rule that can match an element of the
//! page an island is mounted into.

use super::generate_theme_css_string;
use rinch_core::element::ThemeProviderProps;
use rinch_core::{BaseStyles, ComponentStyles};

/// Every style rule's selector list in `css`, split into its selectors. The
/// contents of `@keyframes` (`from`, `50%`) and of descriptor blocks
/// (`@font-face`) are not selectors and are skipped; a conditional group's
/// (`@media`, `@supports`, `@layer`) are rules and are read.
fn selectors(css: &str) -> Vec<String> {
    let mut text = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(start) = rest.find("/*") {
        text.push_str(&rest[..start]);
        let end = rest[start..].find("*/").expect("closed comment") + start + 2;
        rest = &rest[end..];
    }
    text.push_str(rest);

    // Per open block: whether its children are style rules.
    let mut rule_blocks: Vec<bool> = Vec::new();
    let mut out = Vec::new();
    let mut prelude = String::new();
    for ch in text.chars() {
        match ch {
            '{' => {
                let head = prelude.trim().to_string();
                prelude.clear();
                let in_rules = rule_blocks.last().copied().unwrap_or(true);
                if let Some(at) = head.strip_prefix('@') {
                    let name = at.split(|c: char| !c.is_alphanumeric() && c != '-').next();
                    let group = matches!(name, Some("media" | "supports" | "layer"));
                    rule_blocks.push(in_rules && group);
                } else {
                    if in_rules {
                        out.extend(head.split(',').map(|s| s.trim().to_string()));
                    }
                    // A style rule's body is declarations, not rules.
                    rule_blocks.push(false);
                }
            }
            '}' => {
                rule_blocks.pop();
                prelude.clear();
            }
            ';' => prelude.clear(),
            _ => prelude.push(ch),
        }
    }
    out
}

/// A selector that can match only inside rinch's own markup, or the document
/// root that carries the custom properties. What follows the last sibling
/// combinator (`+`, `~`) must name a rinch class or attribute itself or on an
/// ancestor: `.rinch-a + p` matches a page's `p` next to rinch markup, while
/// `.rinch-a h1` and `.rinch-a:focus + .rinch-b` match only rinch's own.
fn is_scoped(selector: &str) -> bool {
    let after_siblings = selector.rsplit(['+', '~']).next().unwrap_or(selector);
    selector == ":root"
        || after_siblings.contains(".rinch-")
        || after_siblings.contains("[data-rinch")
}

fn sheet(base: BaseStyles, components: ComponentStyles, dark: bool) -> String {
    generate_theme_css_string(&ThemeProviderProps {
        base_styles: base,
        component_styles: components,
        dark_mode: dark,
        ..Default::default()
    })
}

/// With the base styles off, the sheet an island injects (component sheet
/// off or layered) is the variables and `.rinch-*` rules: no `html`, `body`,
/// heading, link, `*` or focus rule reaches the page.
#[test]
fn base_styles_off_leaves_no_rule_that_matches_the_page() {
    for components in [ComponentStyles::Off, ComponentStyles::Layered] {
        for dark in [false, true] {
            let css = sheet(BaseStyles::Off, components, dark);
            let unscoped: Vec<String> = selectors(&css)
                .into_iter()
                .filter(|s| !is_scoped(s))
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

/// Only the theme's base styles go: the component sheet is still there when
/// `component_styles` asks for it.
#[test]
fn base_styles_off_keeps_the_component_sheet() {
    let css = sheet(BaseStyles::Off, ComponentStyles::Unlayered, false);
    assert!(css.contains(".rinch-button"));
    assert!(selectors(&css).iter().all(|s| s != "body" && s != "h1"));
}

/// The default is unchanged: the base styles, reduced-motion rule included,
/// are written as before.
#[test]
fn base_styles_global_is_the_default_and_unchanged() {
    assert_eq!(BaseStyles::default(), BaseStyles::Global);
    let css = sheet(BaseStyles::Global, ComponentStyles::Off, false);
    let all = selectors(&css);
    for s in ["html", "body", "h1", "h6", "a", "*"] {
        assert!(all.iter().any(|x| x == s), "{s} missing from {all:?}");
    }
    assert!(css.contains("prefers-reduced-motion"));
    assert_eq!(
        css,
        generate_theme_css_string(&ThemeProviderProps {
            component_styles: ComponentStyles::Off,
            ..Default::default()
        })
    );
}

/// The test's own reader: a selector outside a rinch class is found, and
/// keyframe stops are not taken for selectors.
#[test]
fn selector_reader_finds_unscoped_rules_and_skips_keyframes() {
    let css = "/* c { } */ :root { --a: 1; } @media (x) { body, .rinch-a h1 { m: 0 } } \
               @keyframes k { from { o: 0 } 50% { o: 1 } } .rinch-b + p { c: red }";
    assert_eq!(
        selectors(css),
        [":root", "body", ".rinch-a h1", ".rinch-b + p"]
    );
    let unscoped: Vec<_> = selectors(css)
        .into_iter()
        .filter(|s| !is_scoped(s))
        .collect();
    assert_eq!(unscoped, ["body", ".rinch-b + p"]);
}
