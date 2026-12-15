//! How a scroll container's overlay scrollbar is drawn: `scrollbar-width`
//! and `scrollbar-color`.
//!
//! Each is read from the real CSS property and, where that is `auto`, from a
//! rinch custom property, `--rinch-scrollbar-width` /
//! `--rinch-scrollbar-color` (`from_stylo::scrollbar`). The custom properties
//! came first: with stylo 0.11 both real properties were gecko-only (a
//! codegen-time filter, so the servo build dropped the declaration). Since
//! stylo 0.21 the servo build parses them behind `layout.unimplemented`,
//! which rinch turns on, and since #3512 rinch reads them.
//!
//! The real properties behave as in Chrome: `scrollbar-width` is not
//! inherited, `scrollbar-color` is, and the page scroller takes the root
//! element's values, not `<body>`'s (css-scrollbars-1 §2 and §3;
//! `taffy_sync::root_element`). The custom properties both inherit, as any
//! custom property does, so one declaration on `:root` restyles every scroll
//! region in an app; `<body>` reads its own (inherited) value of them.

use serde::Serialize;

use super::color_serde;

/// How wide a scroll container's overlay scrollbar is drawn — the CSS
/// `scrollbar-width` keywords.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub enum ScrollbarWidthValue {
    /// The default 6px thumb.
    #[default]
    Auto,
    /// A narrower 4px thumb, for dense chrome.
    Thin,
    /// No bar at all: nothing is painted, and nothing is hit-tested either, so
    /// an app that draws its own scrollbar can turn rinch's off rather than
    /// covering it up.
    None,
}

impl ScrollbarWidthValue {
    /// Parse from a CSS keyword. Anything unrecognised is `auto`, matching how
    /// a browser treats an invalid keyword on this property.
    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "thin" => Self::Thin,
            "none" => Self::None,
            _ => Self::Auto,
        }
    }
}

/// What colour a scroll container's overlay scrollbar is drawn in — the CSS
/// `scrollbar-color: <thumb> <track>` shape.
///
/// `thumb: None` means `auto` — the built-in default, which is not a fixed
/// colour: see `paint::scrollbar::thumb_color`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct ScrollbarColorValue {
    /// The thumb's colour, or `None` for `auto`.
    #[serde(serialize_with = "color_serde::serialize")]
    pub thumb: Option<peniko::Color>,
    /// The track's colour. `None` means no track is painted — rinch's bar is
    /// an overlay with no track by default, so this stays absent unless asked
    /// for.
    #[serde(serialize_with = "color_serde::serialize")]
    pub track: Option<peniko::Color>,
}

impl ScrollbarColorValue {
    /// Parse `auto` or `<color> [<color>]`, the `--rinch-scrollbar-color`
    /// syntax (the real property takes exactly two colours; the custom one
    /// also takes a thumb alone).
    ///
    /// Splits on whitespace **outside parentheses**, so `rgb(255 0 0)` stays
    /// one token; a naive `split_whitespace` would tear the modern space-
    /// separated colour syntaxes apart. An unparseable first colour leaves the
    /// whole declaration as `auto` rather than half-applying it.
    pub fn parse(value: &str) -> Self {
        let value = value.trim();
        if value.is_empty() || value.eq_ignore_ascii_case("auto") {
            return Self::default();
        }
        let mut parts: Vec<&str> = Vec::new();
        let (mut depth, mut start) = (0i32, 0usize);
        let bytes = value.as_bytes();
        for (i, b) in bytes.iter().enumerate() {
            match b {
                b'(' => depth += 1,
                b')' => depth -= 1,
                _ if b.is_ascii_whitespace() && depth == 0 => {
                    if i > start {
                        parts.push(&value[start..i]);
                    }
                    start = i + 1;
                }
                _ => {}
            }
        }
        if start < value.len() {
            parts.push(&value[start..]);
        }
        let thumb = parts.first().and_then(|p| crate::layout::parse_color(p));
        if thumb.is_none() {
            return Self::default();
        }
        Self {
            thumb,
            track: parts.get(1).and_then(|p| crate::layout::parse_color(p)),
        }
    }
}
