//! #3191: `BaseStyles::Off` declares nothing on an element of the page an
//! island is mounted into.

mod reader;

use super::generate_theme_css_string;
use reader::{Rule, is_scoped, page_level_declarations, rules, selectors};
use rinch_core::element::ThemeProviderProps;
use rinch_core::{BaseStyles, ComponentStyles};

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
/// rinch-scoped. So no `html`, `body`, heading, link, `*` or bare focus or
/// reduced-motion rule, and no `color-scheme` on `:root`, which would turn a
/// dark page's form controls, scrollbars and canvas light.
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

/// #3194: what the components are designed against stays under `Off`, on
/// rinch's own markup: the border-box reset, the focus ring, and the
/// reduced-motion rule (the last inside its `@media`, which the reader reads
/// into). Each of these rules is scoped, which the test above checks of every
/// rule.
#[test]
fn base_styles_off_keeps_what_the_components_are_designed_against() {
    let css = sheet(BaseStyles::Off, ComponentStyles::Off, false);
    let declaring = |property: &str| -> Vec<Rule> {
        rules(&css)
            .into_iter()
            .filter(|r| r.properties.iter().any(|p| p == property))
            .collect()
    };
    for property in [
        "box-sizing",
        "outline",
        "outline-offset",
        "transition-duration",
    ] {
        let found = declaring(property);
        assert!(!found.is_empty(), "{property}: no rule declares it\n{css}");
        for rule in &found {
            assert!(
                rule.selectors.iter().all(|s| is_scoped(s)),
                "{property}: {rule:?}"
            );
        }
    }
    assert!(css.contains("@media (prefers-reduced-motion: reduce)"));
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
