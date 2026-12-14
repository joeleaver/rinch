//! The preferred colour scheme reaches a running app (#3277): the system's
//! scheme, injected through `rinch::set_system_color_scheme` (the seam rinch's
//! own readers use, so nothing here depends on the desktop it runs on), and
//! the app's override, each restyle the open window on its next frame
//! (`App::adopt_color_scheme`), re-run what reads the reactive getter and,
//! with the `theme` feature, regenerate a theme that follows the scheme.
//!
//! **A program of its own**: the scheme is process-wide, and a test beside it
//! would see it change. One test, so its steps cannot interleave; the theme
//! steps are compiled with the `theme` feature (the landing tier's
//! `feature-gated` shard), the rest under the default features.

#![cfg(all(feature = "testing", feature = "windowing"))]

use rinch::ColorScheme;
use rinch::prelude::*;
use rinch::testing::TestApp;

const CSS: &str = ".t { width: 100px; height: 10px }
     @media (prefers-color-scheme: dark) { .t { width: 7px } }
     .bg { height: 10px; color: var(--rinch-color-body, red) }";

fn probe_ui(__scope: &mut RenderScope) -> NodeHandle {
    rsx! {
        div {
            style { {CSS} }
            div { class: "t", id: "t" }
            div { class: "bg", id: "bg" }
            p { id: "scheme", {|| format!("{:?}", rinch::color_scheme())} }
        }
    }
}

fn settled(mut app: TestApp) -> TestApp {
    app.settle();
    app
}

#[cfg(not(feature = "theme"))]
fn probe() -> TestApp {
    settled(TestApp::builder(probe_ui).mount())
}

#[cfg(feature = "theme")]
fn probe_with(theme: rinch::ThemeProviderProps) -> TestApp {
    settled(TestApp::builder(probe_ui).theme(theme).mount())
}

#[cfg(feature = "theme")]
fn following() -> rinch::ThemeProviderProps {
    rinch::ThemeProviderProps {
        follow_color_scheme: true,
        // Ignored while following.
        dark_mode: true,
        ..Default::default()
    }
}

#[cfg(feature = "theme")]
fn probe() -> TestApp {
    probe_with(following())
}

/// The theme's body colour, in a window with a fixed light or dark theme.
#[cfg(feature = "theme")]
fn body_colour(dark_mode: bool) -> String {
    let app = probe_with(rinch::ThemeProviderProps {
        dark_mode,
        ..Default::default()
    });
    app.computed_style("#bg", "color").unwrap()
}

fn width_and_text(app: &TestApp) -> (f32, String) {
    (app.bounds("#t").width, app.text("#scheme"))
}

#[test]
fn the_system_scheme_and_the_override_reach_a_running_window() {
    #[cfg(feature = "theme")]
    let (light_body, dark_body) = (body_colour(false), body_colour(true));
    #[cfg(feature = "theme")]
    assert_ne!(
        light_body, dark_body,
        "precondition: the schemes' bodies differ"
    );
    #[cfg(feature = "theme")]
    let body = |app: &TestApp| app.computed_style("#bg", "color").unwrap();

    assert_eq!(
        rinch::color_scheme(),
        ColorScheme::Light,
        "no system scheme: light"
    );
    let mut app = probe();
    assert_eq!(width_and_text(&app), (100.0, "Light".into()));
    #[cfg(feature = "theme")]
    assert_eq!(body(&app), light_body, "a following theme starts light");

    rinch::set_system_color_scheme(Some(ColorScheme::Dark));
    app.settle();
    assert_eq!(
        width_and_text(&app),
        (7.0, "Dark".into()),
        "#3277: the system turning dark restyles the open window \
         (`prefers-color-scheme`) and wakes the getter"
    );
    #[cfg(feature = "theme")]
    assert_eq!(body(&app), dark_body, "and regenerates the following theme");

    rinch::set_color_scheme(Some(ColorScheme::Light));
    app.settle();
    assert_eq!(
        width_and_text(&app),
        (100.0, "Light".into()),
        "the app's override wins over the system"
    );
    #[cfg(feature = "theme")]
    assert_eq!(body(&app), light_body);

    rinch::set_color_scheme(None);
    app.settle();
    assert_eq!(
        width_and_text(&app),
        (7.0, "Dark".into()),
        "back to following the system"
    );
    #[cfg(feature = "theme")]
    assert_eq!(body(&app), dark_body);

    // A window opened while the scheme is dark opens dark.
    let fresh = probe();
    assert_eq!(width_and_text(&fresh), (7.0, "Dark".into()));

    #[cfg(feature = "theme")]
    {
        // A theme that does not follow stays as `dark_mode` says, while the
        // media query answers the scheme regardless.
        let fixed = probe_with(rinch::ThemeProviderProps::default());
        assert_eq!(fixed.bounds("#t").width, 7.0);
        assert_eq!(body(&fixed), light_body, "a fixed light theme stays light");

        // The thread-global theme slot follows too.
        let slot = || rinch::core::get_current_theme_css().unwrap();
        rinch::update_theme(&following());
        assert!(
            slot().contains("color-scheme: dark"),
            "the slot starts dark"
        );
        rinch::set_system_color_scheme(Some(ColorScheme::Light));
        app.settle();
        assert!(
            slot().contains("color-scheme: light"),
            "and is generated again when the scheme changes"
        );
        rinch::update_theme(&rinch::ThemeProviderProps::default());
        rinch::set_system_color_scheme(Some(ColorScheme::Dark));
        app.settle();
        assert!(
            slot().contains("color-scheme: light"),
            "props that do not follow replace the following ones"
        );
    }
}
