//! #3191: an island mounted with `BaseStyles::Off` leaves the page it is
//! mounted into looking as the page's own stylesheet says.
//!
//! The page styles its `body`, `h1` and `a` the way a site's theme does. The
//! computed styles of the page's own elements are read before and after an
//! island mounts. With `BaseStyles::Global` (the control) the theme sheet's
//! base styles, coming after the page's sheet with the same specificity,
//! replace them; with `Off` nothing changes.

use crate::page_frame::page_test;
use rinch_core::dom::{NodeHandle, RenderScope};
use rinch_core::element::ThemeProviderProps;
use rinch_core::{BaseStyles, ComponentStyles};

/// The page's own look: a dark theme with a serif body, spaced headings and
/// underlined links. Each property is one the base styles also set.
const PAGE_CSS: &str = "body { margin: 24px; font-family: Georgia, serif; \
                        color: rgb(230, 230, 210); background: rgb(16, 24, 48); } \
                        h1 { margin: 40px 0 12px; } \
                        a { color: rgb(240, 180, 90); text-decoration: underline; }";

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

/// The computed values the page's sheet sets, for its body, heading and link.
type Look = Vec<(&'static str, &'static str, String)>;

fn page_look() -> Look {
    let doc = document();
    let window = web_sys::window().unwrap();
    let mut out = Vec::new();
    for (selector, props) in [
        ("body", &["margin-top", "font-family", "color"][..]),
        ("#page-h1", &["margin-top", "margin-bottom"][..]),
        ("#page-a", &["color", "text-decoration-line"][..]),
    ] {
        let el = doc.query_selector(selector).unwrap().unwrap();
        let style = window.get_computed_style(&el).unwrap().unwrap();
        for prop in props {
            out.push((selector, *prop, style.get_property_value(prop).unwrap()));
        }
    }
    out
}

/// Mount one island with `base` into a page styled by [`PAGE_CSS`], and
/// answer the page's look before and after.
fn mount_island(base: BaseStyles) -> (Look, Look) {
    let doc = document();
    // A clean head: no theme sheet from an earlier test of this page.
    while let Ok(Some(el)) = doc.query_selector("[data-rinch-theme]") {
        el.remove();
    }
    let page_style = doc.create_element("style").unwrap();
    page_style.set_text_content(Some(PAGE_CSS));
    doc.head().unwrap().append_child(&page_style).unwrap();
    let content = doc.create_element("main").unwrap();
    content
        .set_inner_html(r##"<h1 id="page-h1">Post</h1><p><a id="page-a" href="#">link</a></p>"##);
    doc.body().unwrap().append_child(&content).unwrap();
    let host = doc.create_element("section").unwrap();
    doc.body().unwrap().append_child(&host).unwrap();

    let before = page_look();
    let root = rinch_web::mount_into(
        &host,
        ThemeProviderProps {
            base_styles: base,
            component_styles: ComponentStyles::Off,
            ..Default::default()
        },
        |scope: &mut RenderScope| -> NodeHandle {
            let p = scope.create_element("p");
            p.append_child(&scope.create_text("island"));
            p
        },
    );
    let after = page_look();

    root.unmount();
    host.remove();
    content.remove();
    page_style.remove();
    while let Ok(Some(el)) = doc.query_selector("[data-rinch-theme]") {
        el.remove();
    }
    rinch::update_theme(&ThemeProviderProps::default());
    (before, after)
}

#[page_test]
fn an_island_without_base_styles_leaves_the_page_alone() {
    let (before, after) = mount_island(BaseStyles::Off);
    assert_eq!(before, after, "mounting the island restyled the page");
}

/// The control: the same page and island with the default base styles is
/// restyled, so the test above can see a restyle.
#[page_test]
fn control_an_island_with_base_styles_restyles_the_page() {
    let (before, after) = mount_island(BaseStyles::Global);
    let changed: Vec<_> = before
        .iter()
        .zip(&after)
        .filter(|(b, a)| b != a)
        .map(|(b, _)| (b.0, b.1))
        .collect();
    for expected in [
        ("body", "margin-top"),
        ("body", "color"),
        ("#page-h1", "margin-top"),
        ("#page-a", "text-decoration-line"),
    ] {
        assert!(
            changed.contains(&expected),
            "{expected:?} unchanged under Global; changed: {changed:?}"
        );
    }
}
