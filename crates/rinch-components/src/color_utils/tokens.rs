//! The CSS values a component's `color` prop stands for.

/// Whether a component's `color` prop is a raw CSS colour (`#…`, `rgb(…)`,
/// `rgba(…)`, `hsl(…)`, `hsla(…)`) rather than a theme palette name.
///
/// The branch ActionIcon, Loader and others take before building
/// `var(--rinch-color-{name}-6)` from a palette name.
pub fn is_raw_css_color(color: &str) -> bool {
    color.starts_with('#') || color.starts_with("rgb") || color.starts_with("hsl")
}

/// The custom-property family of a theme colour name: `--rinch-primary-color`
/// for `"primary"`, else `--rinch-color-{name}`. The one place a name becomes
/// a variable name, so no helper can spell `"primary"` as a palette the theme
/// does not define (#3036).
pub(crate) fn color_family(name: &str) -> String {
    if name == "primary" {
        "--rinch-primary-color".to_string()
    } else {
        format!("--rinch-color-{name}")
    }
}

/// The solid fill of a `color` prop: a raw CSS colour as it is, `"primary"`
/// as `var(--rinch-primary-color)` (the theme's primary shade), and any other
/// name as its shade 6.
pub(crate) fn fill_value(color: &str) -> String {
    if color == "primary" {
        format!("var({})", color_family(color))
    } else {
        shade_value(color, 6)
    }
}

/// One shade of a `color` prop: a raw CSS colour as it is, a name as
/// `var({family}-{shade})`.
pub(crate) fn shade_value(color: &str, shade: u8) -> String {
    if is_raw_css_color(color) {
        color.to_string()
    } else {
        format!("var({}-{shade})", color_family(color))
    }
}

/// The background a `color` prop gives inherited text (Mark, Highlight): a raw
/// CSS colour as it is, a name as its `{family}-light-active` token, which the
/// theme declares as shade 2 in the light scheme and as the colour at 25% in
/// the dark one, where shade 2 would leave the light text unreadable. A family
/// an app defines with shades only falls back to its shade 2.
pub(crate) fn mark_value(color: &str) -> String {
    if is_raw_css_color(color) {
        color.to_string()
    } else {
        let shade = shade_value(color, 2);
        format!("var({}-light-active, {shade})", color_family(color))
    }
}

/// The text colour that reads on a component's `color` prop when it fills
/// (#2208): for a palette name, its theme token
/// `var(--rinch-color-{name}-contrast)`, and for `"primary"`
/// `var(--rinch-primary-color-contrast)`; for a raw CSS colour,
/// [`rinch_theme::contrast_text`] of it (`white` or `black`; `white` for a
/// colour it cannot read, such as `hsl(…)`).
pub fn contrast_for(color: &str) -> String {
    contrast_value(color, &color_family(color), None)
}

/// The text colour that reads on `color`'s solid fill: the one rule behind
/// [`contrast_for`] and [`ColorTokens::contrast`] (#3020). For a raw CSS
/// colour it is [`rinch_theme::contrast_text`] of it and `family` is unused;
/// for a name it is the `{family}-contrast` token, with `fallback` as the
/// `var()` fallback when one is given.
fn contrast_value(color: &str, family: &str, fallback: Option<&str>) -> String {
    if is_raw_css_color(color) {
        rinch_theme::contrast_text(color).to_string()
    } else if let Some(fallback) = fallback {
        format!("var({family}-contrast, {fallback})")
    } else {
        format!("var({family}-contrast)")
    }
}

/// The inline custom properties a component writes for its `color` prop:
/// `{prefix}-color` (the fill: the raw colour, the palette's shade 6, or the
/// theme's primary colour for `"primary"`) and
/// `{prefix}-contrast` (the text on that fill, [`contrast_for`]).
///
/// ```
/// use rinch_components::color_utils::accent_vars;
/// assert_eq!(
///     accent_vars("--rinch-tabs", "yellow"),
///     "--rinch-tabs-color: var(--rinch-color-yellow-6); \
///      --rinch-tabs-contrast: var(--rinch-color-yellow-contrast)"
/// );
/// assert_eq!(
///     accent_vars("--rinch-tabs", "#ffe066"),
///     "--rinch-tabs-color: #ffe066; --rinch-tabs-contrast: black"
/// );
/// ```
pub fn accent_vars(prefix: &str, color: &str) -> String {
    format!(
        "{prefix}-color: {}; {prefix}-contrast: {}",
        fill_value(color),
        contrast_for(color)
    )
}

/// The CSS values a component's `color` prop stands for, in the shape of the
/// theme's variant tokens (#2879): the solid colour and its `light` family.
///
/// - a raw CSS colour ([`is_raw_css_color`]) is the solid colour, with its
///   light tint mixed from it, the colour itself as the text on the tint,
///   and [`rinch_theme::contrast_text`] of it as the text on the solid colour;
/// - `"primary"` reads `--rinch-primary-color` and its `-light…` and
///   `-contrast` tokens;
/// - any other name reads `--rinch-color-{name}-6`,
///   `--rinch-color-{name}-light…` and `--rinch-color-{name}-contrast`, so a
///   palette name and an app's own token family named the same way both work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColorTokens {
    /// The solid colour (a filled background, an outline's border).
    pub base: String,
    /// The `light` variant's background.
    pub light: String,
    /// The accent colour on the `light` background.
    pub light_color: String,
    /// Strong accent on the `light` background (a title).
    pub light_strong: String,
    /// Body text on the `light` background.
    pub light_text: String,
    /// Text on the solid colour (#2208): for a name, its family's contrast
    /// token with `white` as the `var()` fallback for a family that has
    /// none (`var(--rinch-color-{name}-contrast, white)`); for a raw colour,
    /// `white` or `black` computed from it, as [`contrast_for`] does.
    pub contrast: String,
}

/// [`ColorTokens`] for a non-empty `color` prop value.
pub fn color_tokens(color: &str) -> ColorTokens {
    // The token family a name reads (unused for a raw colour).
    let prefix = color_family(color);
    let contrast = contrast_value(color, &prefix, Some("white"));
    if is_raw_css_color(color) {
        ColorTokens {
            base: color.to_string(),
            light: format!("color-mix(in srgb, {color} 10%, transparent)"),
            light_color: color.to_string(),
            light_strong: color.to_string(),
            light_text: color.to_string(),
            contrast,
        }
    } else {
        ColorTokens {
            base: fill_value(color),
            light: format!("var({prefix}-light)"),
            light_color: format!("var({prefix}-light-color)"),
            light_strong: format!("var({prefix}-light-color-strong)"),
            light_text: format!("var({prefix}-light-text)"),
            contrast,
        }
    }
}
