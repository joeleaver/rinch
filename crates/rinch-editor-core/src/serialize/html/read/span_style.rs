//! What a `<span>`'s `style` says beside the marks of an app's own.

use super::*;
use crate::serialize::html_sources::same_colour;

/// The character formatting a `style` says, as the tag of the mark the reader makes of
/// it and whether it puts that mark on or takes it off, in the order it is applied. See
/// [`HtmlParser::span_marks`] for what counts.
pub(super) fn style_formats(style: &str) -> Vec<(&'static str, bool)> {
    let lower =
        |property: &str| parse_style(style, property).map(|v| v.trim().to_ascii_lowercase());
    let mut out = Vec::new();
    let bold = lower("font-weight").and_then(|weight| match weight.as_str() {
        "bold" | "bolder" => Some(true),
        "normal" | "lighter" => Some(false),
        n => n.parse::<f32>().ok().map(|n| n >= 600.0),
    });
    out.extend(bold.map(|on| ("strong", on)));
    let italic = lower("font-style").and_then(|font_style| {
        if font_style == "normal" {
            Some(false)
        } else {
            (font_style.starts_with("italic") || font_style.starts_with("oblique")).then_some(true)
        }
    });
    out.extend(italic.map(|on| ("em", on)));
    // A decoration is drawn over an inner element's text whatever that
    // element says, so `none` takes nothing off.
    for property in ["text-decoration", "text-decoration-line"] {
        for word in lower(property).unwrap_or_default().split_ascii_whitespace() {
            match word {
                "underline" => out.push(("u", true)),
                "line-through" => out.push(("s", true)),
                _ => {}
            }
        }
    }
    match lower("vertical-align").as_deref() {
        Some("sub") => out.push(("sub", true)),
        Some("super") => out.push(("sup", true)),
        _ => {}
    }
    out
}

/// The styles the app marks read from one `<span>` are themselves shown with
/// ([`MarkSpan::write`](crate::schema::MarkSpan::write)). A declaration of the span that
/// says the same is that rendering, not formatting of its own: a mark shown in red is not
/// red text besides. One that says something else (a page's own markup) is read as on any
/// other span, and so is any other element around or inside this one, which is where the
/// writer puts a real colour.
#[derive(Default)]
pub(super) struct OwnStyles(Vec<String>);

impl OwnStyles {
    /// Note what `mark`, read from the span, is shown with.
    pub(super) fn add(&mut self, mark: &Mark) {
        let style = mark_span_attrs(mark)
            .into_iter()
            .flatten()
            .find(|(name, _)| name.eq_ignore_ascii_case("style"));
        self.0.extend(style.map(|(_, value)| value));
    }

    /// Whether one of the marks gives `property` this colour. Compared as colours: a
    /// browser copies `#f00` as `rgb(255, 0, 0)`.
    pub(super) fn has_colour(&self, property: &str, colour: &str) -> bool {
        self.0
            .iter()
            .filter_map(|style| parse_style(style, property))
            .any(|own| same_colour(&own, colour))
    }

    /// Whether one of the marks says this of [`style_formats`].
    pub(super) fn has_format(&self, tag: &str, on: bool) -> bool {
        self.0
            .iter()
            .any(|style| style_formats(style).contains(&(tag, on)))
    }
}
