//! Theme properties: [`ThemeProviderProps`] and how rinch's component sheet
//! joins the cascade ([`ComponentStyles`]).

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
