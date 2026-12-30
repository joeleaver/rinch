//! What paint needs to draw a native form control (`paint::range_control`).

use serde::Serialize;

use super::color_serde;

/// `appearance`, `accent-color` and `color-scheme`, as a native control is
/// painted by them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct ControlStyle {
    /// `appearance` is not `none`: the control draws itself.
    pub native: bool,
    /// `accent-color`, `None` for `auto`. Inherited. Stylo's servo build
    /// parses no `accent-color`; it reaches the cascade as
    /// `--rinch-accent-color` (`crate::webkit_box::rewrite`).
    #[serde(serialize_with = "color_serde::serialize")]
    pub accent: Option<peniko::Color>,
    /// [`Self::accent`] under a dark colour scheme: another colour only where
    /// `accent-color` holds a `light-dark()`.
    #[serde(serialize_with = "color_serde::serialize")]
    pub accent_dark: Option<peniko::Color>,
    /// The schemes `color-scheme` names, resolved against the document's
    /// preference when painted ([`ControlStyle::is_dark`]).
    pub scheme_light: bool,
    pub scheme_dark: bool,
}

impl ControlStyle {
    /// Whether the element's used colour scheme is dark, as Stylo's servo
    /// Device decides it for `light-dark()`.
    pub fn is_dark(&self, prefers_dark: bool) -> bool {
        if self.scheme_light != self.scheme_dark {
            self.scheme_dark
        } else {
            prefers_dark
        }
    }
}
