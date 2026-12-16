//! The page's `<style>` elements: app CSS and the one theme sheet.

/// Marker attribute identifying the one page-global theme `<style>` element.
///
/// Private to the theme path on purpose: a theme update *replaces the text* of
/// the element it matches, so anything else wearing this marker would be
/// silently clobbered by the next dark-mode toggle. App CSS injected through
/// [`WebDocument::inject_style`](super::WebDocument::inject_style) is deliberately left unmarked (#155).
const THEME_STYLE_MARKER: &str = "data-rinch-theme";
const THEME_STYLE_SELECTOR: &str = "[data-rinch-theme]";

/// Append a fresh `<style>` to `<head>`, optionally stamped with a marker attribute.
pub(super) fn append_style_element(doc: &web_sys::Document, css: &str, marker: Option<&str>) {
    let Ok(style) = doc.create_element("style") else {
        return;
    };
    if let Some(marker) = marker {
        style.set_attribute(marker, "true").ok();
    }
    style.set_text_content(Some(css));
    if let Some(head) = doc.head() {
        head.append_child(&style).ok();
    }
}

/// Update the theme `<style>` in place, or create it if this is the first call.
///
/// Updating in place (rather than appending a regenerated sheet) keeps the theme
/// at a stable document position *before* every app stylesheet, so app CSS always
/// cascades over it — the same invariant `RinchDocument::set_theme_css` maintains
/// on desktop.
pub(super) fn upsert_theme_style(doc: &web_sys::Document, css: &str) {
    if let Ok(Some(el)) = doc.query_selector(THEME_STYLE_SELECTOR) {
        el.set_text_content(Some(css));
    } else {
        append_style_element(doc, css, Some(THEME_STYLE_MARKER));
    }
}

/// Update (or inject) the page-global theme `<style data-rinch-theme>` in the
/// document head, independent of any one `WebDocument`.
///
/// Theme CSS is page-global (one `<style>` shared by every root), so the
/// signal-change hook uses this to keep it current regardless of which root
/// triggered the change. Idempotent: updates the existing element if present.
pub fn update_theme_style_global(css: &str) {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };
    upsert_theme_style(&doc, css);
}
