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
    /// Whether to enable dark mode. Ignored while
    /// [`follow_color_scheme`](Self::follow_color_scheme) is on.
    pub dark_mode: bool,
    /// Follow the preferred colour scheme instead of `dark_mode` (#3277): the
    /// theme is dark while `rinch::color_scheme()` is dark — the desktop's
    /// light/dark setting unless the app overrides it with
    /// `rinch::set_color_scheme` — and is generated again when that changes.
    /// Off by default: a theme stays as `dark_mode` sets it.
    pub follow_color_scheme: bool,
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
/// that shortens every animation and transition, and the `color-scheme` the
/// `:root` block declares beside the custom properties. A whole-page app
/// wants them. An island mounted into a page with its own stylesheet does
/// not: they come after the page's sheet with the same specificity, so they
/// replace its body colour and font, its heading margins, its link look and
/// its colour scheme (a dark page's form controls and scrollbars turn light).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BaseStyles {
    /// The theme sheet is the `:root` block (the custom properties and
    /// `color-scheme`) followed by the base styles (the default, and what
    /// rinch always did).
    #[default]
    Global,
    /// The theme sheet declares nothing on an element outside rinch's own
    /// markup: its `:root` block holds only the `--rinch-*` custom
    /// properties, which change no computed style until a rule reads them,
    /// and the theme's `color-scheme`, which `Global` declares on `:root` (so
    /// on the whole page, its form controls and scrollbars included), is
    /// declared only on elements with a `rinch-…` class and on the full-page
    /// root `<div id="rinch-root">` a web `mount` creates (#3195). So mounting
    /// leaves the page's own elements as its stylesheet styles them, and the
    /// app's content inherits the page's font and colour. The variables are
    /// still defined, for the component sheet and the app's own CSS. The
    /// components keep their look and their native parts in the theme's
    /// scheme, and keep the three base rules they are designed against,
    /// declared on the elements with a `rinch-…` class only (#3194):
    /// `border-box` sizing, the focus ring and the reduced-motion rule. The
    /// app's own elements get none of the three.
    Off,
}
