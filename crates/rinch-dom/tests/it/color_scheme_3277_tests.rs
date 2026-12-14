//! The preferred colour scheme on desktop (#3277).
//!
//! Every document's Stylo `Device` used to be built with
//! `PrefersColorScheme::Light`, so `@media (prefers-color-scheme: dark)` never
//! matched and `light-dark()` always took its light arm, whatever the desktop
//! asked for. `RinchDocument::set_prefers_dark_color_scheme` now gives the
//! Device the scheme and restyles the document.
//!
//! The media fixtures read a width a query sets: 7px when it matches, 100px
//! when it does not. The colour fixtures read the computed `color`.

use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;

fn element(doc: &mut RinchDocument, class: &str) -> NodeId {
    let body = doc.body();
    let t = doc.create_element("div");
    doc.set_attribute(t, "class", class);
    doc.append_child(body, t);
    t
}

fn width(doc: &RinchDocument, t: NodeId) -> f32 {
    doc.tree.get(t.0).unwrap().layout.width
}

fn colour(doc: &RinchDocument, t: NodeId) -> (u8, u8, u8) {
    let c = doc.tree.get(t.0).unwrap().computed_style.color.unwrap();
    let [r, g, b, _] = c.to_rgba8().to_u8_array();
    (r, g, b)
}

/// Each query and whether it matches under a light, then a dark, preference:
/// what Chrome answers.
const QUERIES: &[(&str, bool, bool)] = &[
    ("(prefers-color-scheme: dark)", false, true),
    ("(prefers-color-scheme: light)", true, false),
    ("not (prefers-color-scheme: dark)", true, false),
    ("screen and (prefers-color-scheme: dark)", false, true),
];

#[test]
fn prefers_color_scheme_answers_the_documents_scheme() {
    for &(query, light, dark) in QUERIES {
        let mut doc = RinchDocument::new();
        doc.load_css(&format!(
            "div {{ height: 1px }} .t {{ width: 100px }} @media {query} {{ .t {{ width: 7px }} }}"
        ));
        let t = element(&mut doc, "t");
        let want = |m: bool| if m { 7.0 } else { 100.0 };

        doc.resolve_layout(800.0, 600.0);
        assert!(!doc.prefers_dark_color_scheme(), "a document starts light");
        assert_eq!(width(&doc, t), want(light), "`@media {query}`, light");

        doc.set_prefers_dark_color_scheme(true);
        doc.resolve_layout(800.0, 600.0);
        assert_eq!(
            width(&doc, t),
            want(dark),
            "#3277: `@media {query}` under a dark preference, at the same \
             viewport — the Device was always built light"
        );

        doc.set_prefers_dark_color_scheme(false);
        doc.resolve_layout(800.0, 600.0);
        assert_eq!(width(&doc, t), want(light), "`@media {query}`, light again");
    }
}

/// A change restyles every kind of author sheet: `load_css`, the theme slot
/// and a `<style>` element.
#[test]
fn a_change_of_scheme_restyles_every_kind_of_sheet() {
    let mut doc = RinchDocument::new();
    doc.load_css("div { height: 1px } .a, .b, .c { width: 100px }");
    doc.load_css("@media (prefers-color-scheme: dark) { .a { width: 7px } }");
    // The theme slot cascades before the app's sheets: `!important` to win.
    doc.set_theme_css("@media (prefers-color-scheme: dark) { .b { width: 8px !important } }");
    let body = doc.body();
    let style = doc.create_element("style");
    let text = doc.create_text("@media (prefers-color-scheme: dark) { .c { width: 9px } }");
    doc.append_child(style, text);
    doc.append_child(body, style);
    let els = ["a", "b", "c"].map(|c| element(&mut doc, c));
    let widths = |doc: &RinchDocument| els.map(|e| width(doc, e));

    doc.resolve_layout(800.0, 600.0);
    assert_eq!(widths(&doc), [100.0; 3]);
    doc.set_prefers_dark_color_scheme(true);
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(
        widths(&doc),
        [7.0, 8.0, 9.0],
        "dark: every sheet answers it"
    );
    doc.set_prefers_dark_color_scheme(false);
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(widths(&doc), [100.0; 3], "and light again");
}

/// `light-dark()` takes the dark arm only where the element's `color-scheme`
/// allows dark and the preference is dark. A page that names no scheme stays
/// light under a dark preference, as in Chrome (`color-scheme: normal` is
/// light only there; the UA sheet's `:root { color-scheme: light }` is what
/// keeps servo's Device from answering the preference for it).
#[test]
fn light_dark_follows_the_scheme_where_color_scheme_allows_it() {
    const RED: (u8, u8, u8) = (255, 0, 0);
    const BLUE: (u8, u8, u8) = (0, 0, 255);
    let css = ".t { color: light-dark(rgb(255, 0, 0), rgb(0, 0, 255)) }
        .both { color-scheme: light dark }
        .dark { color-scheme: dark }";
    let mut doc = RinchDocument::new();
    doc.load_css(css);
    let plain = element(&mut doc, "t");
    let both = element(&mut doc, "t both");
    let dark_only = element(&mut doc, "t dark");
    let all = |doc: &RinchDocument| [plain, both, dark_only].map(|t| colour(doc, t));

    doc.resolve_layout(800.0, 600.0);
    assert_eq!(all(&doc), [RED, RED, BLUE], "light preference");

    doc.set_prefers_dark_color_scheme(true);
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(
        all(&doc),
        [RED, BLUE, BLUE],
        "#3277: dark preference — `light dark` follows it, a page that names \
         no scheme stays light"
    );
}

/// The system colours take the same scheme: `Canvas` is dark under a dark
/// preference on an element that allows both.
#[test]
fn system_colours_follow_the_scheme() {
    let mut doc = RinchDocument::new();
    doc.load_css(":root { color-scheme: light dark } .t { color: Canvas }");
    let t = element(&mut doc, "t");
    doc.resolve_layout(800.0, 600.0);
    let light = colour(&doc, t);
    doc.set_prefers_dark_color_scheme(true);
    doc.resolve_layout(800.0, 600.0);
    let dark = colour(&doc, t);
    assert!(
        light.0 > 200 && dark.0 < 60,
        "Canvas: light {light:?}, dark {dark:?}"
    );
}

/// Setting the scheme the document already has does nothing: no restyle.
#[test]
fn the_same_scheme_again_restyles_nothing() {
    let mut doc = RinchDocument::new();
    doc.load_css(".t { width: 10px; height: 1px }");
    element(&mut doc, "t");
    doc.resolve_layout(800.0, 600.0);
    doc.tree.perf.end_frame();
    doc.set_prefers_dark_color_scheme(false);
    doc.resolve_layout(800.0, 600.0);
    let s = doc.tree.perf.end_frame();
    assert_eq!(
        s.get(rinch_dom::perf::Counter::FullRestyleTheme),
        0,
        "no change, no restyle: {s:?}"
    );
    doc.set_prefers_dark_color_scheme(true);
    doc.resolve_layout(800.0, 600.0);
    let s = doc.tree.perf.end_frame();
    assert_eq!(
        s.get(rinch_dom::perf::Counter::FullRestyleTheme),
        1,
        "positive control: a change restyles once: {s:?}"
    );
}
