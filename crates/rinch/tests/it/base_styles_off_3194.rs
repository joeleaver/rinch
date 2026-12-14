//! `BaseStyles::Off` (#3191) keeps rinch's components looking as designed
//! (#3194): their elements keep `box-sizing: border-box` and the theme's focus
//! ring, which `Global` gives every element of the page, while an element of
//! the app's (or a host page's) own markup, with no `rinch-` class, gets
//! neither.

use rinch::prelude::*;
use rinch::testing::TestApp;
use rinch_core::{BaseStyles, ComponentStyles};

/// A text input (padded and bordered by the component sheet), a button, and a
/// padded `div` of the app's own with no rinch class.
fn app(base: BaseStyles) -> TestApp {
    TestApp::builder(|__scope: &mut RenderScope| {
        rsx! {
            div {
                div { style: "width: 300px", TextInput { placeholder: "name" } }
                Button { "Go" }
                div { id: "own", style: "width: 100px; padding: 10px; border: 2px solid black" }
            }
        }
    })
    .theme(ThemeProviderProps {
        base_styles: base,
        component_styles: ComponentStyles::Unlayered,
        ..Default::default()
    })
    .mount()
}

fn border_box(app: &TestApp, selector: &str) -> bool {
    app.computed_style(selector, "box-sizing-border-box")
        .as_deref()
        == Some("true")
}

/// The text input's field is border-box under `Off` as under `Global`, so it
/// is the size its design gives it in both; the app's own `div` is content-box
/// under `Off`, as the page's elements are left as their own sheet says.
#[test]
fn off_keeps_the_components_border_box_and_leaves_the_apps_markup() {
    let global = app(BaseStyles::Global);
    let off = app(BaseStyles::Off);
    let field = ".rinch-text-input__input";
    assert!(border_box(&global, field));
    assert!(
        border_box(&off, field),
        "#3194: the field lost border-box under Off"
    );
    let size = |app: &TestApp| {
        let b = app.bounds(field);
        (b.width, b.height)
    };
    assert_eq!(
        size(&off),
        size(&global),
        "the field's size differs under Off"
    );
    assert!(border_box(&off, ".rinch-button"));

    assert!(border_box(&global, "#own"), "Global resets every element");
    assert!(
        !border_box(&off, "#own"),
        "Off restyled the app's own element"
    );
    assert_eq!(off.bounds("#own").width, 124.0, "100 + 2 * (10 + 2)");
}

/// Tab onto the button: the theme's 2px ring draws under `Off` as under
/// `Global`.
#[test]
fn off_keeps_the_focus_ring_on_components() {
    for base in [BaseStyles::Global, BaseStyles::Off] {
        let mut app = app(base);
        let ring = |app: &TestApp| app.computed_style(".rinch-button", "outline-width");
        assert_eq!(ring(&app).as_deref(), Some("0.0"), "{base:?}: no ring yet");
        // The text input comes first in Tab order, then the button.
        app.press_key("Tab");
        app.press_key("Tab");
        app.settle();
        let focused = app.focused().expect("Tab focused something");
        assert_eq!(
            app.attribute(focused, "class")
                .as_deref()
                .map(|c| c.contains("rinch-button")),
            Some(true),
            "{base:?}: the button has focus"
        );
        assert_eq!(
            ring(&app).as_deref(),
            Some("2.0"),
            "{base:?}: #3194: Tab draws the theme's ring"
        );
    }
}
