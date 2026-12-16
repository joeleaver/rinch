//! CSS variable generation for the theme.
//!
//! Generates CSS custom properties (variables) from theme values.

use crate::colors::ColorName;
use crate::radius::RadiusSize;
use crate::shadows::ShadowSize;
use crate::spacing::SpacingSize;
use crate::theme::Theme;
use crate::typography::{FontSize, HeadingLevel};

/// The selector of every element of rinch's own markup: each carries a
/// `rinch-…` class, first or later in its class list. [`generate_island_css`]
/// scopes the theme's `color-scheme` to it.
pub const RINCH_MARKUP_SELECTOR: &str = "[class^=\"rinch-\"], [class*=\" rinch-\"]";

/// The full-page root `WebDocument::new` wraps a mounted app in (`<div
/// id="rinch-root">`). An attribute selector, not `#rinch-root`, so it has
/// the specificity of [`RINCH_MARKUP_SELECTOR`]'s (0,1,0). [`generate_island_css`]
/// declares the theme's `color-scheme` on it beside rinch's markup.
pub const RINCH_ROOT_SELECTOR: &str = "[id=\"rinch-root\"]";

/// Generate CSS variables from a theme.
///
/// The `:root` block of `--rinch-*` custom properties, with the theme's
/// `color-scheme` declared on `:root` too, then the `prefers-reduced-motion`
/// rule over every element when [`Theme::respect_reduced_motion`] is set. Both
/// of those style the whole page; [`generate_island_css`] is the variant for
/// a page rinch does not own.
pub fn generate_css_variables(theme: &Theme) -> String {
    let mut css = write_custom_properties(theme, true);
    if theme.respect_reduced_motion {
        push_reduced_motion(&mut css, "*, *::before, *::after");
    }
    css
}

/// The `prefers-reduced-motion` rule over `selectors`: every animation and
/// transition shortened to (nearly) nothing.
fn push_reduced_motion(css: &mut String, selectors: &str) {
    css.push_str("@media (prefers-reduced-motion: reduce) {\n");
    css.push_str(&format!("  {selectors} {{\n"));
    css.push_str("    animation-duration: 0.01ms !important;\n");
    css.push_str("    animation-iteration-count: 1 !important;\n");
    css.push_str("    transition-duration: 0.01ms !important;\n");
    css.push_str("  }\n");
    css.push_str("}\n\n");
}

/// The `box-sizing: border-box` reset over `selectors`.
fn push_border_box(css: &mut String, selectors: &str) {
    css.push_str(&format!("{selectors} {{\n"));
    css.push_str("  box-sizing: border-box;\n");
    css.push_str("}\n\n");
}

/// The focus-ring rules [`Theme::focus_ring`] asks for, each focus
/// pseudo-class written after `scope`: empty for the page-wide base styles,
/// `:where(…)` to keep them on rinch's own markup at the same specificity.
fn push_focus_rules(css: &mut String, theme: &Theme, scope: &str) {
    let ring = |css: &mut String| {
        css.push_str(&format!("{scope}:focus-visible {{\n"));
        css.push_str(
            "  outline: var(--rinch-focus-ring-width, 2px) solid var(--rinch-primary-color);\n",
        );
        css.push_str("  outline-offset: 2px;\n");
        css.push_str("}\n\n");
    };
    match theme.focus_ring {
        crate::theme::FocusRing::Always => ring(css),
        crate::theme::FocusRing::Auto => {
            css.push_str(&format!("{scope}:focus:not(:focus-visible) {{\n"));
            css.push_str("  outline: none;\n");
            css.push_str("}\n\n");
            ring(css);
        }
        crate::theme::FocusRing::Never => {
            css.push_str(&format!("{scope}:focus {{\n"));
            css.push_str("  outline: none;\n");
            css.push_str("}\n\n");
        }
    }
}

/// Generate the theme CSS for an island in a page someone else styles
/// (#3191): it declares nothing on an element outside rinch's own markup.
///
/// The `:root` block holds the `--rinch-*` custom properties alone, which
/// change no computed style until a rule reads them through `var()`. The
/// theme's `color-scheme` (`light` or `dark`), which [`generate_css_variables`]
/// declares on `:root` and so on the whole page, is declared on
/// [`RINCH_MARKUP_SELECTOR`] instead: rinch's elements, and what they contain,
/// draw their native parts (scrollbars, a field's caret and selection, a date
/// picker) in the theme's scheme, as the components paint in the theme's
/// colours, and the page keeps its own. The same rule matches the full-page
/// root `WebDocument::new` creates (`<div id="rinch-root">`, by
/// [`RINCH_ROOT_SELECTOR`]), so app markup inside it with no `rinch-` class
/// of its own inherits the theme's scheme too (#3195); an island mounted into
/// a host element of the page leaves that host's scheme alone.
///
/// Of the base styles, the three rules the components are designed against
/// are kept, on [`RINCH_MARKUP_SELECTOR`] alone (#3194): `box-sizing:
/// border-box` on rinch's elements and their `::before`/`::after`, the focus
/// ring [`Theme::focus_ring`] asks for, and the `prefers-reduced-motion` rule
/// when [`Theme::respect_reduced_motion`] is set. Each wraps the selector in
/// `:where()`, so it has the specificity of its page-wide form in
/// [`generate_theme_css`] and loses to a component rule the same way. The
/// element rules (`html`, `body`, headings, links, code, form controls) are
/// not written: they style the page's markup, not rinch's.
pub fn generate_island_css(theme: &Theme) -> String {
    let mut css = write_custom_properties(theme, false);
    let scheme = if theme.dark_mode { "dark" } else { "light" };
    css.push_str(&format!(
        "{RINCH_MARKUP_SELECTOR}, {RINCH_ROOT_SELECTOR} {{\n  color-scheme: {scheme};\n}}\n\n"
    ));
    let own = format!(":where({RINCH_MARKUP_SELECTOR})");
    push_border_box(&mut css, &format!("{own}, {own}::before, {own}::after"));
    push_focus_rules(&mut css, theme, &own);
    if theme.respect_reduced_motion {
        push_reduced_motion(&mut css, &format!("{own}, {own}::before, {own}::after"));
    }
    css
}

/// The `:root` block of custom properties, with `color-scheme: light|dark`
/// among them when `scheme_on_root` is set.
fn write_custom_properties(theme: &Theme, scheme_on_root: bool) -> String {
    let mut css = String::with_capacity(8192);

    css.push_str(":root {\n");

    // Colors
    for color_name in ColorName::all() {
        let palette = theme.colors.get(*color_name);
        let name = color_name.css_name();
        for (i, shade) in palette.shades().iter().enumerate() {
            css.push_str(&format!(
                "  --rinch-color-{}-{}: {};\n",
                name,
                i,
                shade.hex()
            ));
        }
    }

    // Primary color aliases
    css.push_str(&format!(
        "  --rinch-primary-color: var(--rinch-color-{}-{});\n",
        theme.primary_color.css_name(),
        theme.primary_shade
    ));
    for i in 0..10 {
        css.push_str(&format!(
            "  --rinch-primary-color-{}: var(--rinch-color-{}-{});\n",
            i,
            theme.primary_color.css_name(),
            i
        ));
    }

    // Contrast tokens (#2208): the text colour that reads on each colour's
    // filled shade (6) and on the primary colour, the same in both schemes
    // because the filled shades do not flip. Filled components paint their
    // text with these; an app may set them in its own stylesheet.
    for color_name in ColorName::all() {
        css.push_str(&format!(
            "  --rinch-color-{}-contrast: {};\n",
            color_name.css_name(),
            crate::colors::contrast_text(theme.colors.get(*color_name).shade(6).hex())
        ));
    }
    css.push_str(&format!(
        "  --rinch-primary-color-contrast: {};\n",
        crate::colors::contrast_text(theme.primary_color_value())
    ));

    // Spacing
    for size in SpacingSize::all() {
        css.push_str(&format!(
            "  --rinch-spacing-{}: {};\n",
            size.css_name(),
            theme.spacing.get(*size)
        ));
    }

    // Radius
    for size in RadiusSize::all() {
        css.push_str(&format!(
            "  --rinch-radius-{}: {};\n",
            size.css_name(),
            theme.radius.get(*size)
        ));
    }
    css.push_str(&format!(
        "  --rinch-radius-default: var(--rinch-radius-{});\n",
        theme.default_radius.css_name()
    ));

    // Shadows
    for size in ShadowSize::all() {
        css.push_str(&format!(
            "  --rinch-shadow-{}: {};\n",
            size.css_name(),
            theme.shadows.get(*size)
        ));
    }

    // Font sizes
    for size in FontSize::all() {
        css.push_str(&format!(
            "  --rinch-font-size-{}: {};\n",
            size.css_name(),
            theme.font_sizes.get(*size)
        ));
    }

    // Line heights
    for size in FontSize::all() {
        css.push_str(&format!(
            "  --rinch-line-height-{}: {};\n",
            size.css_name(),
            theme.line_heights.get(*size)
        ));
    }

    // Headings
    for level in HeadingLevel::all() {
        let style = theme.headings.get(*level);
        let name = level.css_name();
        css.push_str(&format!(
            "  --rinch-{}-font-size: {};\n",
            name, style.font_size
        ));
        css.push_str(&format!(
            "  --rinch-{}-line-height: {};\n",
            name, style.line_height
        ));
        css.push_str(&format!(
            "  --rinch-{}-font-weight: {};\n",
            name, style.font_weight
        ));
    }

    // Font families
    css.push_str(&format!("  --rinch-font-family: {};\n", theme.font_family));
    css.push_str(&format!(
        "  --rinch-font-family-monospace: {};\n",
        theme.font_family_monospace
    ));

    // Color scheme
    if theme.dark_mode {
        if scheme_on_root {
            css.push_str("  color-scheme: dark;\n");
        }
        css.push_str("  --rinch-color-scheme: dark;\n");
        // Dark mode body colors
        css.push_str("  --rinch-color-body: var(--rinch-color-dark-7);\n");
        css.push_str("  --rinch-color-surface: var(--rinch-color-dark-6);\n");
        css.push_str("  --rinch-color-text: var(--rinch-color-dark-0);\n");
        css.push_str("  --rinch-color-dimmed: var(--rinch-color-dark-2);\n");
        css.push_str("  --rinch-color-border: var(--rinch-color-dark-4);\n");
        // Alias retained for components that reference `--rinch-color-default-border`
        // (color picker, context menu, floating panel). Same value as `--rinch-color-border`.
        css.push_str("  --rinch-color-default-border: var(--rinch-color-dark-4);\n");
        css.push_str("  --rinch-color-placeholder: var(--rinch-color-dark-3);\n");
        // Dark mode control colors
        css.push_str("  --rinch-color-default: var(--rinch-color-dark-5);\n");
        css.push_str("  --rinch-color-default-hover: var(--rinch-color-dark-4);\n");
        css.push_str("  --rinch-color-filled: var(--rinch-color-dark-6);\n");
        css.push_str("  --rinch-color-filled-hover: var(--rinch-color-dark-5);\n");
        // Component-state tokens (used by Select and apps' own lists). As in
        // Mantine, a hovered option is a neutral shade (the same as a hovered
        // menu item, `--rinch-color-default`) and the selected one a light tint
        // of the primary colour (Mantine's `light` variant: in the dark scheme
        // primary-color-0 is near-white, so it is the primary at 15% instead).
        // Hover, selected and `default-hover` are three different colours (#2727).
        css.push_str("  --rinch-color-state-disabled: var(--rinch-color-dark-6);\n");
        css.push_str("  --rinch-color-option-hover: var(--rinch-color-dark-5);\n");
        css.push_str(
            "  --rinch-color-option-selected: color-mix(in srgb, var(--rinch-primary-color) 15%, transparent);\n",
        );
        // A hovered selected row (Tree, #2871): Mantine's `light-hover`.
        css.push_str(
            "  --rinch-color-option-selected-hover: color-mix(in srgb, var(--rinch-primary-color) 25%, transparent);\n",
        );
        // A keyboard focus ring (Checkbox, Radio, Switch) and the Mark /
        // Highlight background (#2879): primary-2 and yellow-2 are near-white
        // here, so they are translucent tints instead.
        css.push_str(
            "  --rinch-color-focus-ring: color-mix(in srgb, var(--rinch-primary-color) 50%, transparent);\n",
        );
        css.push_str(
            "  --rinch-color-mark: color-mix(in srgb, var(--rinch-color-yellow-6) 35%, transparent);\n",
        );
        // Dark mode titlebar: dark background with primary color text/icons
        css.push_str("  --rinch-titlebar-bg: var(--rinch-color-surface);\n");
        css.push_str("  --rinch-titlebar-text: var(--rinch-primary-color);\n");
        css.push_str("  --rinch-titlebar-icon: var(--rinch-primary-color);\n");
        css.push_str("  --rinch-titlebar-hover: rgba(255, 255, 255, 0.1);\n");
        css.push_str("  --rinch-titlebar-active: rgba(255, 255, 255, 0.15);\n");
    } else {
        if scheme_on_root {
            css.push_str("  color-scheme: light;\n");
        }
        css.push_str("  --rinch-color-scheme: light;\n");
        // Light mode body colors
        css.push_str("  --rinch-color-body: var(--rinch-color-gray-0);\n");
        css.push_str("  --rinch-color-surface: var(--rinch-color-white, #ffffff);\n");
        css.push_str("  --rinch-color-text: var(--rinch-color-gray-9);\n");
        css.push_str("  --rinch-color-dimmed: var(--rinch-color-gray-6);\n");
        css.push_str("  --rinch-color-border: var(--rinch-color-gray-3);\n");
        // Alias retained for components that reference `--rinch-color-default-border`.
        css.push_str("  --rinch-color-default-border: var(--rinch-color-gray-3);\n");
        css.push_str("  --rinch-color-placeholder: var(--rinch-color-gray-5);\n");
        // Light mode control colors
        css.push_str("  --rinch-color-default: var(--rinch-color-gray-2);\n");
        css.push_str("  --rinch-color-default-hover: var(--rinch-color-gray-3);\n");
        css.push_str("  --rinch-color-filled: var(--rinch-color-gray-1);\n");
        css.push_str("  --rinch-color-filled-hover: var(--rinch-color-gray-2);\n");
        // Component-state tokens: a hovered option is a neutral gray (as a
        // hovered menu item, `--rinch-color-default`), the selected one keeps
        // the Mantine light-primary tint. They used to share it (#2727).
        css.push_str("  --rinch-color-state-disabled: var(--rinch-color-gray-1);\n");
        css.push_str("  --rinch-color-option-hover: var(--rinch-color-gray-2);\n");
        css.push_str("  --rinch-color-option-selected: var(--rinch-primary-color-0);\n");
        css.push_str("  --rinch-color-option-selected-hover: var(--rinch-primary-color-1);\n");
        css.push_str("  --rinch-color-focus-ring: var(--rinch-primary-color-2);\n");
        css.push_str("  --rinch-color-mark: var(--rinch-color-yellow-2);\n");
        // Light mode titlebar: primary color background with white text/icons
        css.push_str("  --rinch-titlebar-bg: var(--rinch-primary-color);\n");
        css.push_str("  --rinch-titlebar-text: white;\n");
        css.push_str("  --rinch-titlebar-icon: white;\n");
        css.push_str("  --rinch-titlebar-hover: rgba(255, 255, 255, 0.2);\n");
        css.push_str("  --rinch-titlebar-active: rgba(255, 255, 255, 0.3);\n");
    }

    // The width of the keyboard focus rings the theme and the components
    // draw (#3751): the theme's own outline below and the components' rings (the Checkbox,
    // Radio and Switch box-shadows, the Slider thumb's, a Stepper step's and
    // a Tree row's outline). `FocusRing::Never` makes it `0px`, which draws
    // none of them, so the components follow `Theme::focus_ring` without
    // knowing it. Isolated content (`HtmlView`) keeps its browser-like UA
    // ring, as no theme rule reaches it.
    let ring_width = match theme.focus_ring {
        crate::theme::FocusRing::Never => "0px",
        crate::theme::FocusRing::Auto | crate::theme::FocusRing::Always => "2px",
    };
    css.push_str(&format!("  --rinch-focus-ring-width: {ring_width};\n"));

    // Variant tokens (#2879), Mantine's `light` variant family, for every
    // palette colour and the primary. Light scheme: the palette's light shades,
    // the values these components always used. Dark scheme: the colour as a
    // translucent tint over the surface, and lighter text on it.
    for color_name in ColorName::all() {
        let name = color_name.css_name();
        push_variant_tokens(
            &mut css,
            theme.dark_mode,
            &format!("--rinch-color-{name}"),
            &format!("var(--rinch-color-{name}-6)"),
            &|i| format!("var(--rinch-color-{name}-{i})"),
        );
    }
    push_variant_tokens(
        &mut css,
        theme.dark_mode,
        "--rinch-primary-color",
        "var(--rinch-primary-color)",
        &|i| format!("var(--rinch-primary-color-{i})"),
    );

    css.push_str("}\n\n");
    css
}

/// Writes one colour's `light` variant tokens (#2879):
///
/// | token | light scheme | dark scheme |
/// |---|---|---|
/// | `{prefix}-light` | shade 0 | `tint` at 15% |
/// | `{prefix}-light-hover` | shade 1 | `tint` at 20% |
/// | `{prefix}-light-active` | shade 2 | `tint` at 25% |
/// | `{prefix}-light-color` | shade 6 | shade 4 |
/// | `{prefix}-light-color-strong` | shade 7 | shade 3 |
/// | `{prefix}-light-text` | shade 9 | `--rinch-color-text` |
///
/// The dark tints are `color-mix(... transparent)`, so they lie over whatever
/// surface the component sits on, as `--rinch-color-option-selected` does.
fn push_variant_tokens(
    css: &mut String,
    dark: bool,
    prefix: &str,
    tint: &str,
    shade: &dyn Fn(usize) -> String,
) {
    let mix = |pct: u32| format!("color-mix(in srgb, {tint} {pct}%, transparent)");
    let rows: [(&str, String); 6] = if dark {
        [
            ("light", mix(15)),
            ("light-hover", mix(20)),
            ("light-active", mix(25)),
            ("light-color", shade(4)),
            ("light-color-strong", shade(3)),
            ("light-text", "var(--rinch-color-text)".to_string()),
        ]
    } else {
        [
            ("light", shade(0)),
            ("light-hover", shade(1)),
            ("light-active", shade(2)),
            ("light-color", shade(6)),
            ("light-color-strong", shade(7)),
            ("light-text", shade(9)),
        ]
    };
    for (suffix, value) in rows {
        css.push_str(&format!("  {prefix}-{suffix}: {value};\n"));
    }
}

/// Generate base CSS styles for the theme (body styles, etc.).
pub fn generate_base_styles(theme: &Theme) -> String {
    let mut css = String::with_capacity(2048);

    // CSS reset and base styles
    push_border_box(&mut css, "*, *::before, *::after");

    css.push_str("html {\n");
    css.push_str("  font-size: 16px;\n");
    css.push_str("  -webkit-font-smoothing: antialiased;\n");
    css.push_str("  -moz-osx-font-smoothing: grayscale;\n");
    css.push_str("}\n\n");

    css.push_str("body {\n");
    css.push_str("  margin: 0;\n");
    css.push_str("  padding: 0;\n");
    css.push_str("  font-family: var(--rinch-font-family);\n");
    css.push_str("  font-size: var(--rinch-font-size-md);\n");
    css.push_str("  line-height: var(--rinch-line-height-md);\n");
    // NOTE: No background-color here — transparent windows need body to be transparent.
    // Components that need an opaque background (e.g., BorderlessWindow) set their own.
    css.push_str("  color: var(--rinch-color-text);\n");
    css.push_str("}\n\n");

    // Heading styles
    for level in HeadingLevel::all() {
        let name = level.css_name();
        css.push_str(&format!("{} {{\n", name));
        css.push_str(&format!("  font-size: var(--rinch-{}-font-size);\n", name));
        css.push_str(&format!(
            "  line-height: var(--rinch-{}-line-height);\n",
            name
        ));
        css.push_str(&format!(
            "  font-weight: var(--rinch-{}-font-weight);\n",
            name
        ));
        css.push_str("  margin: 0;\n");
        css.push_str("}\n\n");
    }

    // Code/pre styles
    css.push_str("code, pre, kbd, samp {\n");
    css.push_str("  font-family: var(--rinch-font-family-monospace);\n");
    css.push_str("}\n\n");

    // Link styles
    css.push_str("a {\n");
    css.push_str("  color: var(--rinch-primary-color);\n");
    css.push_str("  text-decoration: none;\n");
    css.push_str("}\n\n");

    css.push_str("a:hover {\n");
    css.push_str("  text-decoration: underline;\n");
    css.push_str("}\n\n");

    // Form elements: inherit text color from the theme so they're visible in dark mode.
    // Stylo's UA stylesheet sets form element colors to system defaults (e.g. buttontext)
    // which don't adapt to dark mode without color-scheme support in the rendering engine.
    css.push_str("button, input, select, textarea {\n");
    css.push_str("  color: inherit;\n");
    css.push_str("  font-family: inherit;\n");
    css.push_str("}\n\n");

    // Focus styles based on theme setting
    push_focus_rules(&mut css, theme, "");

    css
}

/// Generate the complete CSS for a theme (variables + base styles).
pub fn generate_theme_css(theme: &Theme) -> String {
    let mut css = String::with_capacity(16384);
    css.push_str(&generate_css_variables(theme));
    css.push_str(&generate_base_styles(theme));
    css
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_generate_css_variables() {
        let theme = Theme::default();
        let css = generate_css_variables(&theme);

        // Check that CSS contains expected variables
        assert!(css.contains("--rinch-color-blue-5"));
        assert!(css.contains("--rinch-spacing-md"));
        assert!(css.contains("--rinch-radius-sm"));
        assert!(css.contains("--rinch-font-size-md"));
        assert!(css.contains("--rinch-primary-color"));
    }

    /// #2208: the primary contrast follows the primary colour *and* shade.
    #[test]
    fn primary_contrast_follows_primary_colour_and_shade() {
        let token = |theme: &Theme| {
            let css = generate_css_variables(theme);
            let line = css
                .lines()
                .find(|l| {
                    l.trim_start()
                        .starts_with("--rinch-primary-color-contrast:")
                })
                .expect("the primary contrast token is written")
                .to_string();
            line.trim().to_string()
        };
        assert_eq!(
            token(&Theme::default()),
            "--rinch-primary-color-contrast: white;"
        );
        let yellow = Theme::builder().primary_color(ColorName::Yellow).build();
        assert_eq!(token(&yellow), "--rinch-primary-color-contrast: black;");
        let pale_blue = Theme::builder().primary_shade(2).build();
        assert_eq!(token(&pale_blue), "--rinch-primary-color-contrast: black;");
        let dark = Theme::builder().dark_mode(true).build();
        assert_eq!(token(&dark), "--rinch-primary-color-contrast: white;");
        let css = generate_css_variables(&yellow);
        assert!(css.contains("--rinch-color-lime-contrast: black;"));
        assert!(css.contains("--rinch-color-red-contrast: white;"));
    }

    #[test]
    fn test_generate_base_styles() {
        let theme = Theme::default();
        let css = generate_base_styles(&theme);

        assert!(css.contains("box-sizing: border-box"));
        assert!(css.contains("font-family: var(--rinch-font-family)"));
    }

    /// #3191: the island sheet is the page sheet's `:root` block less its one
    /// non-custom property, `color-scheme`, which moves to a rule on rinch's
    /// own markup and the full-page root (#3195); #3194: then the border-box
    /// reset, the focus ring and the reduced-motion rule, each on rinch's
    /// markup alone through `:where()`.
    #[test]
    fn island_css_moves_the_color_scheme_off_root() {
        for (dark, scheme) in [(false, "light"), (true, "dark")] {
            let theme = Theme::builder().dark_mode(dark).build();
            assert!(theme.respect_reduced_motion, "the default writes it");
            let page = generate_css_variables(&theme);
            let line = format!("  color-scheme: {scheme};\n");
            assert_eq!(page.matches(&line).count(), 1, "{page}");
            let root_end = page.find("}\n\n").expect("the :root block") + 3;
            let root_without_scheme = page[..root_end].replacen(&line, "", 1);

            let own = format!(":where({RINCH_MARKUP_SELECTOR})");
            let island = generate_island_css(&theme);
            assert_eq!(
                island,
                format!(
                    "{root_without_scheme}\
                     {RINCH_MARKUP_SELECTOR}, {RINCH_ROOT_SELECTOR} {{\n  color-scheme: {scheme};\n}}\n\n\
                     {own}, {own}::before, {own}::after {{\n  box-sizing: border-box;\n}}\n\n\
                     {own}:focus:not(:focus-visible) {{\n  outline: none;\n}}\n\n\
                     {own}:focus-visible {{\n  outline: var(--rinch-focus-ring-width, 2px) solid var(--rinch-primary-color);\n  \
                     outline-offset: 2px;\n}}\n\n\
                     @media (prefers-reduced-motion: reduce) {{\n  \
                     {own}, {own}::before, {own}::after {{\n    \
                     animation-duration: 0.01ms !important;\n    \
                     animation-iteration-count: 1 !important;\n    \
                     transition-duration: 0.01ms !important;\n  }}\n}}\n\n"
                )
            );
        }
    }

    /// #3194: the island's focus rules follow [`Theme::focus_ring`] as the
    /// page-wide ones do, scoped; with reduced motion not respected there is
    /// no motion rule.
    #[test]
    fn island_css_follows_the_focus_ring_and_motion_settings() {
        use crate::theme::FocusRing;
        let own = format!(":where({RINCH_MARKUP_SELECTOR})");
        for ring in [FocusRing::Always, FocusRing::Auto, FocusRing::Never] {
            let mut theme = Theme::builder().focus_ring(ring).build();
            theme.respect_reduced_motion = false;
            let island = generate_island_css(&theme);
            let base = generate_base_styles(&theme);
            let page_focus: Vec<&str> = base
                .split("}\n\n")
                .filter(|r| r.contains(":focus"))
                .collect();
            let island_focus: Vec<String> = island
                .split("}\n\n")
                .filter(|r| r.contains(":focus"))
                // Every selector of a rule carries the scope, so strip each.
                .map(|r| r.replace(&own, ""))
                .collect();
            assert_eq!(island_focus, page_focus, "{ring:?}");
            assert!(!island.contains("prefers-reduced-motion"), "{ring:?}");
        }
    }
}
