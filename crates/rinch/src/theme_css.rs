//! The theme sheet: generating it from [`ThemeProviderProps`] and installing
//! it as the thread-global theme the shell, web and android paths follow.

use rinch_core::element::ThemeProviderProps;

/// Generate the theme (+ component) CSS for the given props.
///
/// The theme part is the `:root` custom properties, followed by the base
/// styles unless [`ThemeProviderProps::base_styles`] is
/// [`BaseStyles::Off`](rinch_core::BaseStyles::Off) (#3191); the component
/// part is joined as [`ThemeProviderProps::component_styles`] says.
///
/// Pure: does **not** touch the thread-local theme slot. The shell paths use
/// [`update_theme`] (which writes the slot); an embed `RinchContext` owns its
/// CSS per document instead (issue #138).
#[cfg(feature = "theme")]
pub fn generate_theme_css_string(props: &ThemeProviderProps) -> String {
    use rinch_core::BaseStyles;
    use rinch_theme::{ColorName, RadiusSize, Theme, generate_css_variables, generate_theme_css};

    let mut builder = Theme::builder();

    if let Some(ref color) = props.primary_color
        && let Ok(name) = color.parse::<ColorName>()
    {
        builder = builder.primary_color(name);
    }

    if let Some(ref radius) = props.default_radius
        && let Ok(size) = radius.parse::<RadiusSize>()
    {
        builder = builder.default_radius(size);
    }

    if let Some(ref family) = props.font_family {
        builder = builder.font_family(family.clone());
    }

    if let Some(ref family) = props.font_family_monospace {
        builder = builder.font_family_monospace(family.clone());
    }

    if props.dark_mode {
        builder = builder.dark_mode(true);
    }

    if let Some(shade) = props.primary_shade {
        builder = builder.primary_shade(shade as usize);
    }

    let mut theme = builder.build();
    let css = match props.base_styles {
        BaseStyles::Global => generate_theme_css(&theme),
        // The reduced-motion rule is written with the variables but matches
        // every element of the page (`*, *::before, *::after`), so it is a
        // base style too.
        BaseStyles::Off => {
            theme.respect_reduced_motion = false;
            generate_css_variables(&theme)
        }
    };

    #[cfg(feature = "components")]
    let css = rinch_components::compose_theme_and_component_css(&css, props.component_styles);

    css
}

/// Dynamically update theme CSS at runtime.
///
/// Writes the **thread-global** theme slot, which single-root shell/web/android
/// apps follow. Embed contexts ignore the slot — use
/// `embed::RinchContext::set_theme` there instead (issue #138).
#[cfg(feature = "theme")]
pub fn update_theme(props: &ThemeProviderProps) {
    rinch_core::set_current_theme_css(Some(generate_theme_css_string(props)));
}

/// No-op when theme feature is disabled.
#[cfg(not(feature = "theme"))]
pub fn update_theme(_props: &ThemeProviderProps) {}

/// Set up theme CSS from ThemeProviderProps.
///
/// This is called by the rsx! macro when processing ThemeProvider elements.
/// It ensures the theme CSS is available before Window children build their DOM.
#[cfg(feature = "theme")]
pub fn setup_theme_css(props: &ThemeProviderProps) {
    update_theme(props);
}

/// No-op when theme feature is disabled.
#[cfg(not(feature = "theme"))]
pub fn setup_theme_css(_props: &ThemeProviderProps) {}

#[cfg(all(test, feature = "components"))]
mod tests;
