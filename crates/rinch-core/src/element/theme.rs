//! Theme properties: [`ThemeProviderProps`] and how rinch's sheets join the
//! cascade ([`ComponentStyles`], [`BaseStyles`]).

/// Properties for the ThemeProvider component.
#[derive(Debug, Clone, Default)]
pub struct ThemeProviderProps {
    /// The primary color name (e.g., "blue", "cyan", "red").
    pub primary_color: Option<String>,
    /// The default border radius size (e.g., "xs", "sm", "md", "lg", "xl").
    pub default_radius: Option<String>,
    /// The primary font family.
    pub font_family: Option<String>,
    /// The monospace font family.
    pub font_family_monospace: Option<String>,
    /// Whether to enable dark mode.
    pub dark_mode: bool,
    /// The primary shade index (0-9).
    pub primary_shade: Option<u8>,
    /// How the component stylesheet joins the cascade (#2208): unlayered as
    /// before (the default), in cascade layers that any app rule outranks, or
    /// not at all. Takes effect with the `components` feature.
    pub component_styles: ComponentStyles,
    /// Whether the theme sheet carries its base styles, the element rules
    /// that style the whole page (#3191): on for a whole-page app (the
    /// default), off for an island in a page someone else styles.
    pub base_styles: BaseStyles,
}

/// How rinch's component stylesheet joins the cascade
/// ([`ThemeProviderProps::component_styles`], #2208).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ComponentStyles {
    /// The theme and component sheets are ordinary author CSS ahead of the
    /// app's own (the default, and what rinch always did). An app rule
    /// replaces a component rule when it is at least as specific.
    #[default]
    Unlayered,
    /// The theme sheet is in the cascade layer `rinch-theme` and the
    /// component sheet in `rinch-components` (declared in that order), so
    /// **any** unlayered app rule outranks them whatever its specificity, the
    /// way author CSS outranks a browser's built-in look of its controls.
    /// Without app CSS it paints what [`Unlayered`](Self::Unlayered) paints.
    /// The other side of layers: a layered `!important` (the overlays'
    /// visibility rules) outranks an unlayered app `!important`.
    Layered,
    /// No component stylesheet: the components render their markup and
    /// classes unstyled, for an app that styles them itself. The theme sheet
    /// (variables and base styles) stays, and so does rinch's own window
    /// chrome (the DOM menu bar, the borderless window frame, the text
    /// context menu).
    Off,
}

/// Whether the theme sheet carries its base styles
/// ([`ThemeProviderProps::base_styles`], #3191).
///
/// The base styles are the rules that match elements anywhere in the
/// document: `rinch_theme::generate_base_styles` (the `box-sizing` reset; the
/// `html`, `body`, `h1`–`h6`, `a`, `code`/`pre`/`kbd`/`samp` and form-control
/// defaults; the focus outline rules) and the `prefers-reduced-motion` rule
/// that shortens every animation and transition. A whole-page app wants
/// them. An island mounted into a page with its own stylesheet does not: they
/// come after the page's sheet with the same specificity, so they replace its
/// body colour and font, its heading margins and its link look.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BaseStyles {
    /// The theme sheet is the `:root` custom properties followed by the base
    /// styles (the default, and what rinch always did).
    #[default]
    Global,
    /// The theme sheet is the `:root` custom properties alone. No rule in it
    /// matches an element, so mounting changes no computed style beyond what
    /// the app's own markup and classes ask for, and the app's content
    /// inherits the page's font and colour. The `--rinch-*` variables are
    /// still defined, for the component sheet and the app's own CSS. An app
    /// that uses the components with this keeps their look but loses what the
    /// base styles gave them: `border-box` sizing, the focus ring and the
    /// reduced-motion rule.
    Off,
}
